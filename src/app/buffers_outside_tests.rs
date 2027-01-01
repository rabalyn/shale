//! What changes files behind the window's back, and the open buffers (#1372, DATA-003, DATA-009, ADDON-023, SYNC-013): the move of the source folders
//! into the addons folder follows a note whose buffer has unsaved edits without replacing them, follows a file with an open tab or buffer, and saves nothing
//! at the old paths between its end and its collection; a sync keeps an unsaved drawing that gives no bytes, and reads a note in its own encoding.

use super::addons_move::{Done, MoveGates, TestEnd};
use super::*;
use crate::addons::migrate::{consent, journal, retry, Report};
use crate::encoding::Charset::Windows1252;
use crate::note_props::unstamped;
use eframe::egui;

const MAIL: &str = "---\ntype: email\nsubject: \"Hello\"\ndate: 2026-11-30 10:00\nimported: 2026-12-01\n---\n\n# Hello\n\n![[z_media/2026/11/att.pdf]]\n";
const MAIL_REL: &str = "Mail/2026-12-01 Hello.md";

fn put(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn old_vault(tag: &str) -> test_dir::TestDir {
    let d = test_dir::TestDir::new(tag);
    put(&d, MAIL_REL, MAIL);
    put(&d, "z_media/2026/11/att.pdf", "pdf");
    put(&d, "Home.md", "# Home\n\n[mail](Mail/2026-12-01 Hello.md)\n");
    d
}

fn hermetic() -> crate::git::Git {
    let env = [("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_COUNT", "1"), ("GIT_CONFIG_KEY_0", "init.defaultBranch"), ("GIT_CONFIG_VALUE_0", "main")];
    let mut git = crate::git::Git { program: "git".into(), env: env.iter().map(|(k, v)| (std::ffi::OsString::from(k), std::ffi::OsString::from(v))).collect() };
    crate::git::hide_lfs(&mut git);
    git
}

fn app_on(vault: &Path) -> ShaleApp {
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(vault.to_path_buf()), view: None, keys: None }, false);
    app.sync.git = hermetic();
    app.persist_config = true;
    // this device said yes to the move of the vault: it starts without a question (ADDON-041)
    let root = app.vault.as_ref().map(|v| v.root.clone()).unwrap();
    consent::give(&mut app.cfg.addons_move_yes, &root);
    app
}

/// Frames until the move has ended and been followed.
fn settle(app: &mut ShaleApp, ctx: &egui::Context) {
    let end = Instant::now() + test_dir::HANG_GUARD;
    while app.addons_move.running() {
        assert!(Instant::now() < end, "the move did not end");
        std::thread::sleep(Duration::from_millis(10));
        app.addons_move_tick(ctx);
    }
}

/// Does a file below `dir` hold `needle`?
fn holds(dir: &Path, needle: &str) -> bool {
    std::fs::read_dir(dir).unwrap().any(|e| {
        let p = e.unwrap().path();
        if p.is_dir() {
            holds(&p, needle)
        } else {
            std::fs::read_to_string(&p).is_ok_and(|t| t.contains(needle))
        }
    })
}

fn copies(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.contains("conflict")).collect();
    v.sort();
    v
}

// spec: ADDON-023, DATA-009, DATA-003
#[test]
fn addon_023_a_note_typed_into_while_the_move_runs_keeps_its_edits_when_the_move_rewrote_its_links_and_the_next_save_is_a_conflict_copy() {
    let _cfg = crate::config::testing::TestConfig::new("buffers-outside-move-note");
    let d = old_vault("buffers-outside-move-note");
    let mut app = app_on(&d);
    let ctx = egui::Context::default();
    let home = Path::new("Home.md");
    app.open(home, false);
    app.addons_move_tick(&ctx);
    assert!(app.addons_move.running(), "the move started");
    // typed while the move runs, and not savable (a buffer that is read-only is never written)
    let doc = app.notes.get_mut(home).unwrap();
    doc.text = "# Home\n\nmy typing\n".to_string().into();
    doc.dirty = true;
    doc.unreadable = Some("test: this buffer cannot be saved".into());
    settle(&mut app, &ctx);
    let rewritten = "(addons/Mail/2026/11/2026-12-01%20Hello.md)";
    assert!(std::fs::read_to_string(d.join(home)).unwrap().contains(rewritten), "the move rewrote the link in the file");
    let doc = &app.notes[home];
    assert_eq!((doc.text.to_string(), doc.dirty), ("# Home\n\nmy typing\n".to_string(), true), "the unsaved buffer was not replaced by the file");
    // the next save finds the file changed: the edits go to a conflict copy and the file stays as the move wrote it
    let on_disk = std::fs::read_to_string(d.join(home)).unwrap();
    let doc = app.notes.get_mut(home).unwrap();
    doc.unreadable = None;
    app.save_note(crate::git::TreeGuard::shared_test(), home);
    let found = copies(&d);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(std::fs::read_to_string(d.join(&found[0])).unwrap(), "# Home\n\nmy typing\n", "the edits are in the copy");
    assert_eq!(std::fs::read_to_string(d.join(home)).unwrap(), on_disk, "the file stays as the move wrote it");
}

// spec: ADDON-023, DATA-009
#[test]
fn addon_023_a_file_that_is_no_note_follows_the_move_when_a_tab_or_buffer_is_open_at_its_old_path() {
    let _cfg = crate::config::testing::TestConfig::new("buffers-outside-follow");
    let d = test_dir::TestDir::new("buffers-outside-follow");
    let scene = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap().to_json();
    put(&d, "old/T.txt", "one\n");
    put(&d, "old/D.excalidraw", &scene);
    put(&d, "old/Closed.txt", "closed\n");
    let mut app = app_on(&d);
    app.open(Path::new("old/T.txt"), false);
    app.text_tabs.entry(PathBuf::from("old/T.txt")).or_default().take_disk(&d.join("old/T.txt"));
    app.open(Path::new("old/D.excalidraw"), true);
    // the files are where the move put them
    std::fs::create_dir_all(d.join("addons")).unwrap();
    let moves: Vec<(PathBuf, PathBuf)> = ["T.txt", "D.excalidraw", "Closed.txt"].iter().map(|n| (Path::new("old").join(n), Path::new("addons").join(n))).collect();
    for (from, to) in &moves {
        std::fs::rename(d.join(from), d.join(to)).unwrap();
    }
    app.addons_move_done(Done { report: Report { moves, ..Default::default() }, snapshot: Ok(None) });
    assert!(app.text_tabs.contains_key(Path::new("addons/T.txt")) && !app.text_tabs.contains_key(Path::new("old/T.txt")), "the buffer of the text file follows it");
    assert!(app.drawings.contains_key(Path::new("addons/D.excalidraw")) && !app.drawings.contains_key(Path::new("old/D.excalidraw")), "the drawing follows");
    let views: Vec<View> = app.all_tabs().map(|t| t.view.clone()).collect();
    assert!(views.contains(&View::Text("addons/T.txt".into())) && views.contains(&View::Drawing("addons/D.excalidraw".into())), "{views:?}");
}

// spec: ADDON-023, SYNC-013, DATA-009
#[test]
fn addon_023_nothing_is_saved_at_the_old_path_between_the_end_of_the_move_and_its_collection() {
    for how in ["autosave", "save all", "a change of the note"] {
        let tag = format!("buffers-outside-save-{}", how.replace(' ', "-"));
        let _cfg = crate::config::testing::TestConfig::new(&tag);
        let d = old_vault(&tag);
        let mut app = app_on(&d);
        let ctx = egui::Context::default();
        let mail = Path::new(MAIL_REL);
        app.open(mail, false);
        app.addons_move_tick(&ctx);
        assert!(app.addons_move.running(), "{how}: the move started");
        let doc = app.notes.get_mut(mail).unwrap();
        doc.text = format!("{}typed here\n", doc.text).into();
        doc.dirty = true;
        doc.last_edit = Instant::now() - Duration::from_secs(5);
        // the job has moved the files and let go of the lock, and nobody has collected its result yet
        let end = Instant::now() + test_dir::HANG_GUARD;
        while !(d.join("addons/Mail/2026/11/2026-12-01 Hello.md").is_file() && app.sync.tree.clone().try_hold().is_some()) {
            assert!(Instant::now() < end, "{how}: the move did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
        match how {
            "autosave" => app.autosave(),
            "save all" => {
                let _ = app.flush_all();
            }
            // every edit that saves at once takes the lock the same way
            _ => {
                app.change_note(mail, &|t| {
                    t.push_str("changed\n");
                    true
                });
            }
        }
        assert!(!d.join(mail).exists(), "{how}: the save did not make the old file again");
        // the move is followed and the buffer is saved where the note is now: in the note, or in a conflict copy next to it
        settle(&mut app, &ctx);
        let _ = app.flush_all();
        assert!(!d.join(mail).exists(), "{how}: and still not after the move was followed");
        assert!(holds(&d.join("addons"), "typed here"), "{how}: the typed text is saved in the addons folder");
    }
}

/// A window on a vault with `N.md` open and typed into (not saved), and the vault's folder.
fn typed_window(tag: &str, persist: bool) -> (ShaleApp, test_dir::TestDir) {
    let (mut app, d) = if persist {
        let d = test_dir::TestDir::new(&format!("buffers-outside-{tag}"));
        put(&d, "N.md", "base\n");
        (app_on(&d), d)
    } else {
        app_in(tag, &[("N.md", b"base\n")])
    };
    app.open(Path::new("N.md"), false);
    let doc = app.notes.get_mut(Path::new("N.md")).unwrap();
    doc.text = "base\ntyped\n".to_string().into();
    doc.dirty = true;
    (app, d)
}

/// A move of `N.md` into the addons folder that has ended and that the window has not followed.
fn move_of_n_ended(app: &mut ShaleApp, d: &Path) -> MoveGates {
    let gates = app.addons_move_test_job(Report { moves: vec![(PathBuf::from("N.md"), PathBuf::from("addons/N.md"))], ..Default::default() });
    gates.run_to_the_end(|| {
        std::fs::create_dir_all(d.join("addons")).unwrap();
        std::fs::rename(d.join("N.md"), d.join("addons/N.md")).unwrap();
    });
    gates
}

// spec: ADDON-023, SYNC-013, DATA-003
#[test]
fn addon_023_save_all_after_a_move_that_ended_follows_it_and_saves_the_buffer_at_the_new_path() {
    let _cfg = crate::config::testing::TestConfig::new("buffers-outside-flush-ended");
    let (mut app, d) = typed_window("flush-ended", true);
    let _gates = move_of_n_ended(&mut app, &d);
    assert!(app.addons_move.running(), "the window has not followed the move");
    let _ = app.flush_all();
    assert!(!app.addons_move.running(), "the move was followed");
    assert!(!d.join("N.md").exists(), "nothing was saved at the old path");
    assert_eq!(unstamped(&std::fs::read_to_string(d.join("addons/N.md")).unwrap()), "base\ntyped\n", "the buffer was saved at the new path");
    assert!(copies(&d.join("addons")).is_empty(), "and not as a conflict copy");
}

// spec: ADDON-023, SYNC-013, DATA-003
#[test]
fn addon_023_save_all_while_the_move_has_not_begun_saves_at_the_present_path() {
    let _cfg = crate::config::testing::TestConfig::new("buffers-outside-flush-not-begun");
    let (mut app, d) = typed_window("flush-not-begun", true);
    // the job is there but has not taken the lock: it reads the vault only after it has it
    let _gates = app.addons_move_test_job(Report::default());
    assert!(!app.addons_move.ended_unfollowed());
    let _ = app.flush_all();
    assert!(app.addons_move.running(), "the move is still to come");
    assert_eq!(unstamped(&std::fs::read_to_string(d.join("N.md")).unwrap()), "base\ntyped\n", "saved where the note is");
}

// spec: VAULT-071
#[test]
fn vault_071_a_rename_move_or_trash_while_the_move_has_the_files_is_refused_without_a_wait_and_changes_nothing() {
    let _cfg = crate::config::testing::TestConfig::new("buffers-outside-gate");
    let (mut app, d) = typed_window("gate", false);
    // only a guard against a hang: without the gate each call below waits this long for the lock
    app.sync.tree_wait = Some(Duration::from_millis(50));
    let gates = app.addons_move_test_job(Report::default());
    gates.hold_the_lock();
    let waits = app.sync.tree.waits_here();
    let said = crate::i18n::tr("files-being-moved");
    assert_eq!(app.rename(Path::new("N.md"), "M").unwrap_err(), said, "a rename is refused");
    assert_eq!(app.move_into(Path::new("N.md"), Path::new("sub")).unwrap_err(), said, "a move is refused");
    app.trash(Path::new("N.md"));
    assert_eq!(app.sync.tree.waits_here(), waits, "the window did not wait for the lock");
    // (the callers of a rename and a move show the error they get back)
    assert_eq!(app.toasts.iter().filter(|(t, _)| *t == said).count(), 1, "the move to the trash says why: {:?}", app.toasts);
    assert_eq!(std::fs::read_to_string(d.join("N.md")).unwrap(), "base\n", "the file is as it was");
    assert!(!d.join("M.md").exists() && !d.join("sub").exists() && !d.join(".trash").exists(), "nothing was made");
    let doc = &app.notes[Path::new("N.md")];
    assert_eq!((doc.text.to_string(), doc.dirty), ("base\ntyped\n".to_string(), true), "the typed text stays in the buffer");
    gates.release.send(()).unwrap();
    gates.ended.recv_timeout(test_dir::HANG_GUARD).unwrap();
}

// spec: VAULT-071
#[test]
fn vault_071_a_move_that_has_not_taken_the_lock_yet_refuses_nothing() {
    let _cfg = crate::config::testing::TestConfig::new("buffers-outside-gate-not-begun");
    let (mut app, _d) = typed_window("gate-not-begun", false);
    let _gates = app.addons_move_test_job(Report::default());
    assert!(app.addons_move.running());
    assert!(app.hold_sync_tree().is_some(), "the lock is free and the job has not begun: the action goes on");
}

// spec: DATA-011, ADDON-023, SYNC-013
#[test]
fn data_011_exit_while_the_move_holds_the_lock_rescues_the_text_under_its_old_path_and_makes_no_file_in_the_vault() {
    let (mut app, d) = typed_window("exit-moving", false);
    app.sync.tree_wait = Some(Duration::from_millis(50));
    let gates = app.addons_move_test_job(Report::default());
    gates.hold_the_lock();
    let names = |d: &Path| -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    };
    let before = names(&d);
    eframe::App::on_exit(&mut app);
    let days = crate::recovery::unseen(&app.recovery.root);
    let rescued: Vec<PathBuf> = days.iter().map(|day| day.join("N.md")).filter(|p| p.is_file()).collect();
    assert_eq!(rescued.len(), 1, "the text is in the recovery folder under its path: {days:?}");
    assert_eq!(std::fs::read_to_string(&rescued[0]).unwrap(), "base\ntyped\n");
    assert_eq!(std::fs::read_to_string(d.join("N.md")).unwrap(), "base\n", "the note in the vault is as it was");
    assert_eq!(names(&d), before, "the vault has no new file");
    gates.release.send(()).unwrap();
    gates.ended.recv_timeout(test_dir::HANG_GUARD).unwrap();
}

// spec: VAULT-036, DATA-009, ADDON-023
#[test]
fn addon_023_leaving_the_vault_while_the_move_holds_the_lock_is_refused_and_the_buffer_stays() {
    let (mut app, _d) = typed_window("leave-moving", false);
    app.sync.tree_wait = Some(Duration::from_millis(50));
    let gates = app.addons_move_test_job(Report::default());
    gates.hold_the_lock();
    assert!(!app.prepare_vault_switch(), "a switch is refused");
    assert!(!app.leave_open_vault(), "a close is refused");
    assert!(app.vault.is_some(), "the vault is still open");
    let doc = &app.notes[Path::new("N.md")];
    assert_eq!((doc.text.to_string(), doc.dirty), ("base\ntyped\n".to_string(), true), "the buffer is still there");
    gates.release.send(()).unwrap();
    gates.ended.recv_timeout(test_dir::HANG_GUARD).unwrap();
}

// spec: SYNC-013, BOOK-026
#[test]
fn sync_013_a_property_is_not_kept_when_the_lock_is_not_there_and_the_note_stays_as_it_was() {
    let (mut app, d) = app_in("property-no-lock", &[("N.md", b"base\n")]);
    app.open(Path::new("N.md"), false);
    app.sync.tree_wait = Some(Duration::from_millis(50));
    let _held = app.sync.tree.try_hold().unwrap();
    let r = app.set_note_property_checked(Path::new("N.md"), "print-include-books", Some("true"));
    assert!(r.as_ref().is_err_and(|e| e.contains("still changing files") && e.contains("so the choice is not kept")), "{r:?}");
    let doc = &app.notes[Path::new("N.md")];
    assert_eq!((doc.text.to_string(), doc.dirty), ("base\n".to_string(), false), "the buffer is as it was");
    assert_eq!(std::fs::read_to_string(d.join("N.md")).unwrap(), "base\n");
}

/// How many files below `dir` hold `needle`.
fn count_holding(dir: &Path, needle: &str) -> usize {
    std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).map(|p| if p.is_dir() { count_holding(&p, needle) } else { usize::from(std::fs::read_to_string(&p).is_ok_and(|t| t.contains(needle))) }).sum()
}

// spec: ADDON-023, ADDON-022, DATA-003
#[test]
fn addon_023_a_move_that_ends_in_an_error_after_the_files_moved_is_followed_and_the_next_start_finishes_it_without_a_second_note() {
    let _cfg = crate::config::testing::TestConfig::new("buffers-outside-move-error");
    let d = old_vault("buffers-outside-move-error");
    // the list of what could not be moved cannot be written: `run` ends in an error when everything has moved
    let left = crate::device_local::local_dir(&d).join(retry::FILE);
    std::fs::create_dir_all(&left).unwrap();
    let mut app = app_on(&d);
    let ctx = egui::Context::default();
    let mail = Path::new(MAIL_REL);
    app.open(mail, false);
    app.addons_move_tick(&ctx);
    assert!(app.addons_move.running(), "the move started");
    let doc = app.notes.get_mut(mail).unwrap();
    doc.text = format!("{}typed here\n", doc.text).into();
    doc.dirty = true;
    doc.last_edit = Instant::now() - Duration::from_secs(5);
    settle(&mut app, &ctx);
    let said = app.addons_move.last.clone().unwrap_or_default();
    assert!(said.contains("The move failed") && said.contains("What was moved is followed"), "{said}");
    assert!(d.join("addons/Mail/2026/11/2026-12-01 Hello.md").is_file() && !d.join(mail).exists(), "the note moved");
    assert_ne!(app.vdata.settings.addons_moved, crate::addons::migrate::MOVE_VERSION, "the run did not finish: no marker");
    assert!(journal::interrupted(&d), "the journal stays for the next start");
    // the buffer follows the note: the autosave does not make the old file again
    app.autosave();
    assert!(!d.join(mail).exists(), "nothing was saved at the old path");
    assert_eq!(count_holding(&d.join("addons"), "typed here"), 1, "the typed text is in the addons folder");
    // the cause goes away and the move runs again: it ends, the journal is gone, nothing is lost or there twice
    std::fs::remove_dir_all(&left).unwrap();
    assert!(app.addons_move_start(true));
    settle(&mut app, &ctx);
    assert!(!journal::interrupted(&d) && !d.join(mail).exists());
    assert_eq!(count_holding(&d.join("addons"), "typed here"), 1);
    assert!(d.join("addons/Mail/2026/11/2026-12-01 Hello.md").is_file(), "the note is in the addons folder");
}

// spec: DATA-039, ADDON-023
#[test]
fn data_039_the_move_of_the_source_folders_waits_while_text_is_unsaved_and_the_files_are_busy() {
    let _cfg = crate::config::testing::TestConfig::new("buffers-outside-move-busy");
    let d = old_vault("buffers-outside-move-busy");
    let mut app = app_on(&d);
    app.sync.tree_wait = Some(Duration::from_millis(50));
    let home = Path::new("Home.md");
    app.open(home, false);
    let doc = app.notes.get_mut(home).unwrap();
    doc.text = format!("{}typed here\n", doc.text).into();
    doc.dirty = true;
    let lock = app.sync.tree.try_hold().expect("the files are free");
    assert!(!app.addons_move_start(true));
    assert!(!app.addons_move.running() && app.notes[home].dirty);
    drop(lock);
    assert!(app.addons_move_start(true));
    settle(&mut app, &egui::Context::default());
    assert!(!d.join(MAIL_REL).exists());
    assert!(holds(&d, "typed here"));
}

// spec: ADDON-023, DATA-003
#[test]
fn addon_023_a_move_that_ends_in_an_error_or_a_panic_after_a_note_moved_is_followed_by_the_journal() {
    for (how, end) in [("error", TestEnd::Error("the list of what could not be moved could not be kept".into())), ("panic", TestEnd::Panic)] {
        let tag = format!("buffers-outside-move-{how}");
        let _cfg = crate::config::testing::TestConfig::new(&tag);
        let (mut app, d) = typed_window(&tag, true);
        app.notes.get_mut(Path::new("N.md")).unwrap().last_edit = Instant::now() - Duration::from_secs(5);
        let gates = app.addons_move_test_job_ending(end);
        gates.run_to_the_end(|| {
            // the journal line comes before the rename, as in the real job
            let (mut j, _) = journal::Journal::open(&d).unwrap();
            j.moving(Path::new("N.md"), Path::new("addons/N.md")).unwrap();
            std::fs::create_dir_all(d.join("addons")).unwrap();
            std::fs::rename(d.join("N.md"), d.join("addons/N.md")).unwrap();
        });
        // (collected by the poll, as the frames do; a tick would start the next run, which finds the journal)
        let end = Instant::now() + test_dir::HANG_GUARD;
        while app.addons_move_poll() {
            assert!(Instant::now() < end, "{how}: the result did not come");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(app.addons_move.last.as_deref().is_some_and(|l| l.contains("The move failed") && l.contains("is followed")), "{how}: {:?}", app.addons_move.last);
        assert!(journal::interrupted(&d), "{how}: the journal stays");
        app.autosave();
        assert!(!d.join("N.md").exists(), "{how}: nothing was saved at the old path");
        assert_eq!(unstamped(&std::fs::read_to_string(d.join("addons/N.md")).unwrap()), "base\ntyped\n", "{how}: the text is saved at the new path");
    }
}

// spec: ADDON-023, ADDON-021
#[test]
fn addon_023_an_open_file_whose_original_was_only_copied_stays_at_its_original() {
    let _cfg = crate::config::testing::TestConfig::new("buffers-outside-copied");
    let d = test_dir::TestDir::new("buffers-outside-copied");
    let scene = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap().to_json();
    put(&d, "old/T.txt", "one\n");
    put(&d, "old/D.excalidraw", &scene);
    let mut app = app_on(&d);
    app.open(Path::new("old/T.txt"), false);
    app.text_tabs.entry(PathBuf::from("old/T.txt")).or_default().take_disk(&d.join("old/T.txt"));
    app.open(Path::new("old/D.excalidraw"), true);
    // the copies are made, the originals stay for good (another note embeds them)
    std::fs::create_dir_all(d.join("addons")).unwrap();
    let moves: Vec<(PathBuf, PathBuf)> = ["T.txt", "D.excalidraw"].iter().map(|n| (Path::new("old").join(n), Path::new("addons").join(n))).collect();
    for (from, to) in &moves {
        std::fs::copy(d.join(from), d.join(to)).unwrap();
    }
    let kept = moves.iter().map(|(from, _)| from.clone()).collect();
    app.addons_move_done(Done { report: Report { moves, kept, ..Default::default() }, snapshot: Ok(None) });
    assert!(app.text_tabs.contains_key(Path::new("old/T.txt")) && !app.text_tabs.contains_key(Path::new("addons/T.txt")), "the text file stays at its original");
    assert!(app.drawings.contains_key(Path::new("old/D.excalidraw")) && !app.drawings.contains_key(Path::new("addons/D.excalidraw")), "the drawing stays");
    let views: Vec<View> = app.all_tabs().map(|t| t.view.clone()).collect();
    assert!(views.contains(&View::Text("old/T.txt".into())) && views.contains(&View::Drawing("old/D.excalidraw".into())), "{views:?}");
}

fn app_in(tag: &str, files: &[(&str, &[u8])]) -> (ShaleApp, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("buffers-outside-{tag}"));
    for (name, bytes) in files {
        crate::fsutil::write_atomic(&d.join(name), bytes).unwrap();
    }
    let app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    (app, d)
}

fn synced(rels: &[&str]) -> crate::gitsync::Report {
    crate::gitsync::Report { changed: rels.iter().map(|r| Path::new(r).to_path_buf()).collect(), ..Default::default() }
}

fn scene(n: usize) -> String {
    let mut s = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
    s.elements.truncate(n);
    s.to_json()
}

// spec: SYNC-013, SYNC-014, DATA-009
#[test]
fn sync_013_an_unsaved_drawing_that_gives_no_bytes_stays_in_its_buffer_after_a_sync_and_the_message_names_it() {
    let (mut app, d) = app_in("sync-drawing", &[("D.excalidraw", scene(3).as_bytes())]);
    let rel = Path::new("D.excalidraw");
    app.open(rel, false);
    let doc = app.drawings.get_mut(rel).unwrap();
    doc.scene.elements.truncate(1);
    // a drawing that cannot be turned into bytes: no copy can be made of it
    doc.error = Some("test: no bytes".into());
    doc.dirty = true;
    std::fs::write(d.join(rel), scene(2)).unwrap();
    let root = d.to_path_buf();
    app.after_sync(&root, Ok(synced(&["D.excalidraw"])));
    let doc = &app.drawings[rel];
    assert_eq!((doc.scene.elements.len(), doc.dirty), (1, true), "the drawing stays in its buffer, with its edit");
    assert!(app.toasts.iter().any(|(t, _)| t.contains("Could not save your edits of “D.excalidraw”") && t.contains("stay in the open drawing")), "{:?}", app.toasts);
    assert!(copies(&d).is_empty(), "no copy was made");
    assert_eq!(std::fs::read_to_string(d.join(rel)).unwrap(), scene(2), "the synced file stays");
}

// spec: SYNC-013, SYNC-014, DATA-008
#[test]
fn sync_013_after_a_sync_an_open_windows_1252_note_shows_its_text_and_unsaved_edits_of_it_are_kept_in_a_copy() {
    let cp = |t: &str| Windows1252.encode_single(t).unwrap();
    let (mut app, d) = app_in("sync-1252", &[("N.md", &cp("café old\n")), ("M.md", &cp("café old\n"))]);
    app.open(Path::new("N.md"), false);
    app.open(Path::new("M.md"), true);
    let doc = app.notes.get_mut(Path::new("M.md")).unwrap();
    doc.text = "café Ł\n".to_string().into();
    doc.dirty = true;
    for n in ["N.md", "M.md"] {
        crate::fsutil::write_atomic(&d.join(n), &cp("café synced, longer\n")).unwrap();
    }
    let root = d.to_path_buf();
    app.after_sync(&root, Ok(synced(&["N.md", "M.md"])));
    for n in ["N.md", "M.md"] {
        let doc = &app.notes[Path::new(n)];
        assert_eq!((doc.text.to_string(), doc.dirty, doc.unreadable.clone()), ("café synced, longer\n".to_string(), false, None), "{n}: the buffer shows the text of the synced file");
    }
    let found = copies(&d);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("M "), "{found:?}");
    assert_eq!(std::fs::read_to_string(d.join(&found[0])).unwrap(), "café Ł\n", "the unsaved edits of M are in the copy");
}

// spec: VAULT-075
#[test]
fn vault_075_opening_a_vault_finishes_the_links_of_an_interrupted_rename() {
    use crate::vault::move_journal::{default_base, journals, plan_for_test};
    let _cfg = crate::config::testing::TestConfig::new("journal-open");
    let dir = test_dir::TestDir::new("journal-open");
    std::fs::write(dir.join("a.md"), "[[Old]]\n").unwrap();
    std::fs::write(dir.join("Old.md"), "old\n").unwrap();
    let mut app = crate::app::ShaleApp::build(crate::app::Options { screenshot: None, vault: None, view: None, keys: None }, false);
    app.open_vault(&dir);
    let root = app.vault.as_ref().unwrap().root.clone();
    plan_for_test(&crate::vault::Vault::open(&root).unwrap(), &default_base(), "Old.md", "New.md");
    std::fs::rename(dir.join("Old.md"), dir.join("New.md")).unwrap();
    // break: `recover_moves` in `finish_open_vault`
    app.open_vault(&dir);
    assert_eq!(std::fs::read_to_string(dir.join("a.md")).unwrap(), "[[New]]\n");
    assert!(journals(&default_base(), &root).is_empty());
}
