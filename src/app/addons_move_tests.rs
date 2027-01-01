//! The move in the window (ADDON-020, ADDON-023, ADDON-027 to ADDON-030, ADDON-041, ADDON-008): it asks first, unless this device said yes to the
//! vault; then it starts when a vault is opened, as a task; the syncs and the sources wait; the open tabs, the settings, the marker and the history follow.

use super::addons_move::Phase;
use super::{Options, ShaleApp, View};
use crate::addons::migrate::{self, consent, journal};
use crate::git::history::{self, Reason};
use crate::git::Git;
use eframe::egui;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

const MAIL: &str = "---\ntype: email\nsubject: \"Hello\"\ndate: 2026-11-30 10:00\nimported: 2026-12-01\n---\n\n# Hello\n\n![[z_media/2026/11/att.pdf]]\n";

fn hermetic() -> Git {
    let env = [("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_COUNT", "1"), ("GIT_CONFIG_KEY_0", "init.defaultBranch"), ("GIT_CONFIG_VALUE_0", "main")];
    let mut git = Git { program: "git".into(), env: env.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect() };
    crate::git::hide_lfs(&mut git);
    git
}

fn put(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn old_vault(tag: &str) -> test_dir::TestDir {
    let d = test_dir::TestDir::new(tag);
    put(&d, "Mail/2026-12-01 Hello.md", MAIL);
    put(&d, "z_media/2026/11/att.pdf", "pdf");
    put(&d, "Home.md", "# Home\n\n[mail](Mail/2026-12-01 Hello.md)\n");
    d
}

fn app_on(vault: &Path) -> ShaleApp {
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(vault.to_path_buf()), view: None, keys: None }, false);
    app.sync.git = hermetic();
    app.persist_config = true;
    app
}

/// This device said yes to the move of the vault of `app` (what the question's Move saves, ADDON-041).
fn say_yes(app: &mut ShaleApp) {
    let root = app.vault.as_ref().map(|v| v.root.clone()).unwrap();
    consent::give(&mut app.cfg.addons_move_yes, &root);
}

/// Every file and folder of `root` with its bytes (None: a folder): the vault as it is, to see that nothing changed.
fn snapshot(root: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = e.path();
            let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            if e.file_type().unwrap().is_dir() {
                out.insert(rel, None);
                stack.push(path);
            } else {
                out.insert(rel, Some(std::fs::read(&path).unwrap()));
            }
        }
    }
    out
}

/// Frames until the question of the move is open (the count is done), or it needs none.
fn until(app: &mut ShaleApp, ctx: &egui::Context, phase: Phase) {
    crate::ui_test_support::poll_until("the question of the move", || {
        app.addons_move_tick(ctx);
        app.addons_move.phase == phase
    });
}

/// Frames until the move has ended.
fn settle(app: &mut ShaleApp, ctx: &egui::Context) {
    let end = Instant::now() + test_dir::HANG_GUARD;
    while app.addons_move.running() {
        assert!(Instant::now() < end, "the move did not end");
        std::thread::sleep(Duration::from_millis(10));
        app.addons_move_tick(ctx);
    }
}

// spec: ADDON-020, ADDON-023, ADDON-027
#[test]
fn addon_020_a_vault_with_old_folders_is_moved_when_it_is_opened_while_syncs_and_sources_wait_and_the_window_follows() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-app");
    let d = old_vault("addons-move-app");
    let mut app = app_on(&d);
    // this device said yes to the move of this vault: it starts by itself, without a question (ADDON-041)
    say_yes(&mut app);
    let ctx = egui::Context::default();
    app.open(Path::new("Mail/2026-12-01 Hello.md"), false);
    app.addons_move_tick(&ctx);
    assert!(app.addons_move.running(), "the move starts by itself at the first frame of an opened vault");
    // the syncs and the sources wait while it runs (ADDON-023, ADDON-028)
    assert!(!app.start_sync_with(hermetic()));
    assert!(app.sources_blocked().is_some_and(|w| w.contains("being moved")));
    settle(&mut app, &ctx);
    assert!(app.sources_blocked().is_none());
    assert!(d.join("addons/Mail/2026/11/2026-12-01 Hello.md").is_file() && d.join("addons/Mail/data/2026/11/2026-12-01 Hello files/att.pdf").is_file());
    assert!(!d.join("Mail/2026-12-01 Hello.md").exists() && !d.join("z_media/2026/11/att.pdf").exists());
    // the open tab follows its note, the links of the other note are rewritten, the line is said
    assert!(app.tabbar.tabs.iter().any(|t| matches!(&t.view, View::Note(p) if p == Path::new("addons/Mail/2026/11/2026-12-01 Hello.md"))), "the tab shows the note where it is now");
    assert!(std::fs::read_to_string(d.join("Home.md")).unwrap().contains("(addons/Mail/2026/11/2026-12-01%20Hello.md)"));
    assert!(app.addons_move.last.as_deref().is_some_and(|l| l.starts_with("Moved 1 note and 1 file")), "{:?}", app.addons_move.last);
    // the marker is in the vault's settings file (ADDON-027), and the old folders are no source folders any more
    assert_eq!(app.vdata.settings.addons_moved, migrate::MOVE_VERSION);
    assert_eq!(crate::vault_state::VaultData::load(&d).0.settings.addons_moved, migrate::MOVE_VERSION);
    assert!(crate::source_folders::source_folders(&app.vdata, &app.cfg).iter().all(|f| f.folder.starts_with("addons/")));
    // the next start finds nothing to move and starts nothing
    let mut again = app_on(&d);
    again.addons_move_tick(&ctx);
    assert!(!again.addons_move.running());
}

// spec: ADDON-028
#[test]
fn addon_028_a_vault_moved_by_a_newer_shale_warns_once_and_the_sources_write_nothing() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-newer");
    let d = old_vault("addons-move-newer");
    let mut data = crate::vault_state::VaultData::load(&d).0;
    data.settings.addons_moved = migrate::MOVE_VERSION + 1;
    data.save().unwrap();
    let mut app = app_on(&d);
    let ctx = egui::Context::default();
    app.addons_move_tick(&ctx);
    app.addons_move_tick(&ctx);
    assert!(!app.addons_move.running(), "nothing is moved by a Shale that does not know the layout");
    assert!(d.join("Mail/2026-12-01 Hello.md").is_file());
    assert_eq!(app.toasts.iter().filter(|(t, _)| t.contains("Update Shale")).count(), 1, "told once");
    assert!(app.sources_blocked().is_some_and(|w| w.contains("newer Shale")));
    // the chat archive writes nothing either: its folder is refused with the reason
    assert!(app.archive_folder().unwrap_err().contains("newer Shale"));
}

// spec: ADDON-030
#[test]
fn addon_030_move_now_runs_the_move_at_once_and_says_when_there_is_nothing_to_move() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-now");
    let d = test_dir::TestDir::new("addons-move-now");
    put(&d, "Note.md", "# Note\n");
    let mut app = app_on(&d);
    let ctx = egui::Context::default();
    app.addons_move_tick(&ctx);
    assert!(!app.addons_move.running(), "nothing outside the addons folder: the start does nothing");
    app.addons_move_now();
    app.addons_move_tick(&ctx);
    assert!(app.addons_move.running(), "Move now starts it whatever the start found");
    settle(&mut app, &ctx);
    assert!(app.addons_move.last.as_deref().is_some_and(|l| l.contains("nothing to move")), "{:?}", app.addons_move.last);
    assert_eq!(app.vdata.settings.addons_moved, 0, "an empty vault is no moved vault");
}

// spec: ADDON-023
#[test]
fn addon_023_an_interrupted_move_is_taken_up_at_the_start_before_any_sync() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-interrupted");
    let d = test_dir::TestDir::new("addons-move-interrupted");
    put(&d, "Note.md", "# Note\n");
    let dir = crate::device_local::local_dir(&d);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(journal::FILE), "done a.md\tb.md\n").unwrap();
    let mut app = app_on(&d);
    say_yes(&mut app);
    let ctx = egui::Context::default();
    assert!(!app.start_sync_with(hermetic()), "no sync while a journal is left");
    app.addons_move_tick(&ctx);
    assert!(app.addons_move.running(), "an interrupted run resumes at the start, though the plan is empty");
    settle(&mut app, &ctx);
    assert!(!journal::interrupted(&d));
}

// spec: ADDON-023, SYNC-245
#[test]
fn addon_023_in_a_vault_with_git_private_files_that_move_go_to_the_held_store_and_their_old_places_wait() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-history");
    let d = old_vault("addons-move-history");
    assert!(std::process::Command::new("git").arg("-C").arg(&*d).args(["init", "--quiet"]).envs(hermetic().env.iter().cloned()).status().unwrap().success());
    crate::git::known::trust(&d).unwrap();
    let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&*d).args(["-c", "user.name=T", "-c", "user.email=t@t"]).args(args).envs(hermetic().env.iter().cloned()).status().unwrap().success());
    git(&["add", "-A"]);
    git(&["commit", "--quiet", "-m", "before"]);
    let mut app = app_on(&d);
    say_yes(&mut app);
    app.history.on = true;
    app.history.fake_now = Some(1_000);
    let ctx = egui::Context::default();
    app.addons_move_tick(&ctx);
    settle(&mut app, &ctx);
    let repo = history::locate(&hermetic(), &d, &app.usage.places.history).unwrap();
    let log = repo.run_for_test(&["log", "-z", "--format=%B"]);
    let metas: Vec<history::Meta> = log.split('\0').filter(|m| !m.trim().is_empty()).map(history::parse_message).collect();
    // (the vault's own repository has a start already, SYNC-044)
    assert_eq!(metas.first().map(|m| m.reason), Some(Some(Reason::Move)), "one entry for the move: {metas:?}");
    assert_eq!(metas[0].subject, migrate::COMMIT_SUBJECT);
    assert_eq!(metas.iter().filter(|m| m.reason == Some(Reason::Move)).count(), 1);
    // the note is mail: its new places hold personal data, so they stay on this computer and the removal of the old places waits (SYNC-236, SYNC-237, SYNC-245)
    let shown = repo.run_for_test(&["show", "--name-only", "--no-renames", "--format=", "HEAD"]);
    assert_eq!(shown.lines().filter(|l| !l.is_empty()).collect::<Vec<_>>(), ["Home.md"], "{shown}");
    let tree = repo.run_for_test(&["ls-tree", "-r", "--name-only", "HEAD"]);
    let held = history::held::find(&repo).expect("the store of held-back files");
    let kept = held.run_for_test(&["ls-tree", "-r", "--name-only", "HEAD"]);
    for (old, new) in [("Mail/2026-12-01 Hello.md", "addons/Mail/2026/11/2026-12-01 Hello.md"), ("z_media/2026/11/att.pdf", "addons/Mail/data/2026/11/2026-12-01 Hello files/att.pdf")] {
        assert!(tree.lines().any(|l| l == old) && !tree.lines().any(|l| l == new), "{old} stays in the vault's history, {new} is not in it: {tree}");
        assert!(kept.lines().any(|l| l == new), "{new} is in the store of held-back files: {kept}");
        assert!(d.join(new).is_file() && !d.join(old).exists());
    }
}

// spec: ADDON-023
#[test]
fn addon_023_in_a_vault_with_git_and_a_server_of_ones_own_the_move_is_one_commit_of_all_moved_paths() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-own");
    let d = old_vault("addons-move-own");
    let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&*d).args(["-c", "user.name=T", "-c", "user.email=t@t"]).args(args).envs(hermetic().env.iter().cloned()).status().unwrap().success());
    git(&["init", "--quiet"]);
    git(&["add", "-A"]);
    git(&["commit", "--quiet", "-m", "before"]);
    // (the switch is tied to a server: a made-up address, nothing is contacted)
    git(&["remote", "add", "origin", "https://example.org/notes.git"]);
    crate::git::known::trust(&d).unwrap();
    crate::git::own_server::turn_on(&hermetic(), &d).unwrap();
    let mut app = app_on(&d);
    say_yes(&mut app);
    app.history.on = true;
    app.history.fake_now = Some(1_000);
    let ctx = egui::Context::default();
    app.addons_move_tick(&ctx);
    settle(&mut app, &ctx);
    let repo = history::locate(&hermetic(), &d, &app.usage.places.history).unwrap();
    // the commit holds the old and the new places of the note, of its attachment and of the note that linked to it
    let shown = repo.run_for_test(&["show", "--name-only", "--no-renames", "--format=", "HEAD"]);
    for want in ["Mail/2026-12-01 Hello.md", "addons/Mail/2026/11/2026-12-01 Hello.md", "z_media/2026/11/att.pdf", "addons/Mail/data/2026/11/2026-12-01 Hello files/att.pdf", "Home.md"] {
        assert!(shown.lines().any(|l| l == want), "{want} is in the commit: {shown}");
    }
}

// spec: ADDON-008
#[test]
fn addon_008_changing_the_addons_folder_asks_then_moves_the_folder_with_its_links() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-rename");
    let d = test_dir::TestDir::new("addons-move-rename");
    put(&d, "addons/Mail/2026/11/2026-12-01 Hello.md", "---\ntype: email\nimported: 2026-12-01\n---\n\n# Hello\n");
    put(&d, "Home.md", "# Home\n\n[mail](addons/Mail/2026/11/2026-12-01 Hello.md)\n");
    let mut app = app_on(&d);
    let sources = crate::source_folders::source_folders(&app.vdata, &app.cfg);
    app.addons_field.draft = Some("Quellen".into());
    assert!(!app.addons_field.commit(&d, &mut app.vdata.settings, &sources));
    let (from, to) = app.addons_field.ask.clone().expect("the person is asked");
    assert_eq!(app.vdata.settings.addons_folder, "addons", "the setting waits for the answer");
    app.addons_folder_move(&from, &to);
    assert_eq!(app.vdata.settings.addons_folder, "Quellen");
    assert!(d.join("Quellen/Mail/2026/11/2026-12-01 Hello.md").is_file() && !d.join("addons").exists());
    assert!(std::fs::read_to_string(d.join("Home.md")).unwrap().contains("(Quellen/Mail/2026/11/2026-12-01%20Hello.md)"));
    assert_eq!(crate::vault_state::VaultData::load(&d).0.settings.addons_folder, "Quellen", "saved in the vault's settings");
    // a refused move keeps the setting and says why
    put(&d, "Other/x.md", "x");
    app.addons_field.ask = Some(("Quellen".into(), "Other/x.md/inside".into()));
    app.addons_folder_move("Quellen", "Other/x.md/inside");
    assert_eq!(app.vdata.settings.addons_folder, "Quellen");
    assert!(app.addons_field.problem.as_deref().is_some_and(|p| p.contains("could not be moved")) && app.addons_field.ask.is_none());
}

/// A vault with the addons folder "addons", one note in it and a link to it.
fn filled_addons_vault(tag: &str) -> test_dir::TestDir {
    let d = test_dir::TestDir::new(tag);
    put(&d, "addons/Mail/2026/11/2026-12-01 Hello.md", "---\ntype: email\nimported: 2026-12-01\n---\n\n# Hello\n");
    put(&d, "Home.md", "# Home\n\n[mail](addons/Mail/2026/11/2026-12-01 Hello.md)\n");
    d
}

fn journals_of(vault: &Path) -> usize {
    crate::vault::move_journal::journals(&crate::vault::move_journal::default_base(), vault).len()
}

/// The next start: the setting names the folder where it is, in the window and in the file, and no journal is left.
fn the_setting_is_put_right(d: &Path) {
    let app = app_on(d);
    assert_eq!(app.vdata.settings.addons_folder, "Quellen");
    assert_eq!(crate::vault_state::VaultData::load(d).0.settings.addons_folder, "Quellen");
    assert_eq!(journals_of(d), 0);
}

// spec: ADDON-008, VAULT-075, VAULT-079
#[test]
fn addon_008_a_power_cut_between_the_folder_rename_and_the_setting_is_put_right_at_the_next_start() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-cut");
    let d = filled_addons_vault("addons-move-cut");
    // the rename as the window makes it, cut off before the setting is saved
    let mut vault = crate::vault::Vault::open(&d).unwrap();
    let base = crate::vault::move_journal::default_base();
    let (_, journal) = vault.rename_addons_folder(crate::git::TreeGuard::shared_test(), &base, &[], Path::new("addons"), Path::new("Quellen"), true).unwrap();
    assert!(journal.is_some_and(|j| j.is_file()), "the journal stays until the setting is saved");
    assert_eq!(crate::vault_state::VaultData::load(&d).0.settings.addons_folder, "addons");
    the_setting_is_put_right(&d);
}

// spec: ADDON-008, VAULT-075, VAULT-079
#[test]
fn addon_008_a_setting_that_cannot_be_saved_keeps_the_journal_of_the_folder_move() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-unsaved");
    let d = filled_addons_vault("addons-move-unsaved");
    let mut app = app_on(&d);
    // another program left something that is not the settings: the save is refused and the file is left alone
    put(&d, ".shale/settings.json", "not the settings");
    app.addons_folder_move("addons", "Quellen");
    assert!(d.join("Quellen").is_dir() && !d.join("addons").exists(), "{:?}", app.toasts);
    assert_eq!(journals_of(&d), 1);
    drop(app);
    std::fs::remove_file(d.join(".shale/settings.json")).unwrap();
    the_setting_is_put_right(&d);
}

// spec: ADDON-008, VAULT-079
#[test]
fn addon_008_a_folder_move_that_is_saved_leaves_no_journal() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-saved");
    let d = filled_addons_vault("addons-move-saved");
    let mut app = app_on(&d);
    app.addons_folder_move("addons", "Quellen");
    assert_eq!(app.vdata.settings.addons_folder, "Quellen");
    assert_eq!(journals_of(&d), 0);
}

// spec: ADDON-030
#[test]
fn addon_030_the_button_in_settings_vault_runs_the_move_again_and_the_line_beside_it_says_what_it_did() {
    use crate::app::SettingsTab;
    use crate::ui_test_support::Headless;
    let _cfg = crate::config::testing::TestConfig::new("addons-move-button");
    let d = test_dir::TestDir::new("addons-move-button");
    put(&d, "Note.md", "# Note\n");
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    app.persist_config = true;
    let mut hl = Headless::new_held();
    hl.frames(&mut app, 3);
    app.open_settings(SettingsTab::Vault);
    hl.frames(&mut app, 3);
    assert!(hl.try_label(&mut app, "Move now").is_none(), "the button is not on a page while there is nothing to say or to try again");
    // a run has said something (here that there was nothing to move): the button is there
    app.addons_move.last = Some("Nothing is outside the addons folder: there is nothing to move.".into());
    hl.frames(&mut app, 3);
    // something was left outside the addons folder after the start (an older Shale wrote it)
    put(&d, "Mail/2026-12-02 Late.md", "---\ntype: email\ndate: 2026-12-02 09:00\nimported: 2026-12-02\n---\n\n# Late\n");
    let at = hl.find_label(&mut app, "Move now").center();
    hl.click(&mut app, at, egui::PointerButton::Primary);
    hl.settle_until(&mut app, "the move has ended", |_, app| app.addons_move.last.as_deref().is_some_and(|l| l != "Moving…"));
    assert!(d.join("addons/Mail/2026/12/2026-12-02 Late.md").is_file() && !d.join("Mail/2026-12-02 Late.md").exists(), "the button moved what the start had not seen");
    assert!(app.addons_move.last.as_deref().is_some_and(|l| l.starts_with("Moved 1 note")), "{:?}", app.addons_move.last);
}

/// The vault has a journal of an interrupted move, and a partial copy that it names (what `Journal::open` would remove).
fn foreign_journal(root: &Path) {
    put(root, "partial.md.shale-move", "half");
    let dir = crate::device_local::local_dir(root);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(journal::FILE), "tmp partial.md.shale-move\ndone a.md\tb.md\n").unwrap();
}

// spec: ADDON-041, ADDON-020
#[test]
fn addon_041_without_a_yes_the_question_is_asked_and_not_one_byte_changes_before_the_yes_or_after_not_now_and_the_yes_moves() {
    let cfg = crate::config::testing::TestConfig::new("addons-move-ask");
    let d = old_vault("addons-move-ask");
    let mut app = app_on(&d);
    let ctx = egui::Context::default();
    let before = snapshot(&d);
    until(&mut app, &ctx, Phase::Asking);
    assert!(!app.addons_move.running());
    assert!(matches!(app.modal, Some(crate::app::Modal::AddonsMove)), "the question is a dialog");
    // it names the folder, what moves from where to where, and how many notes get links rewritten
    let q = app.addons_move.question.clone().expect("the question is there");
    assert_eq!(crate::known_vaults::canonical(&q.root), crate::known_vaults::canonical(&d));
    let p = q.preview.expect("the count is there");
    let mail = p.groups.iter().find(|g| g.from == "Mail").expect("the mail note is counted");
    assert_eq!((mail.notes, mail.files, mail.to.as_str()), (1, 1, "addons/Mail"), "{p:?}");
    assert_eq!(p.rewritten, 2, "Home.md and the mail note itself get their links rewritten: {p:?}");
    assert!(!p.interrupted);
    // until the answer the sources and the add-ons write nothing, and the syncs of a vault without a journal are not held
    assert!(app.sources_blocked().is_some_and(|w| w.contains("asks before it moves")), "{:?}", app.sources_blocked());
    for _ in 0..5 {
        app.addons_move_tick(&ctx);
    }
    assert!(!app.addons_move.running() && app.addons_move.phase == Phase::Asking);
    assert_eq!(snapshot(&d), before, "nothing of the vault changed before the yes");
    assert!(!consent::is_given(&app.cfg.addons_move_yes, &d));
    // Not now: nothing changes, and it is not asked again in this session; Move now stays and is the yes
    app.addons_move.not_now();
    app.modal = None;
    for _ in 0..5 {
        app.addons_move_tick(&ctx);
    }
    assert!(app.modal.is_none() && app.addons_move.phase == Phase::Declined, "not asked again");
    assert!(app.addons_move.shows_button(), "Move now is shown while the answer is open");
    assert!(app.sources_blocked().is_some_and(|w| w.contains("Not now")), "{:?}", app.sources_blocked());
    assert_eq!(snapshot(&d), before, "nothing of the vault changed after Not now");
    app.addons_move_now();
    app.addons_move_tick(&ctx);
    assert!(app.addons_move.running(), "the click of Move now is the yes: it moves");
    settle(&mut app, &ctx);
    assert!(d.join("addons/Mail/2026/11/2026-12-01 Hello.md").is_file() && !d.join("Mail/2026-12-01 Hello.md").exists());
    assert!(app.sources_blocked().is_none());
    // the yes is in the device settings, by the resolved path, before the move changed anything; the vault holds none
    assert!(consent::is_given(&app.cfg.addons_move_yes, &d));
    assert!(std::fs::read_to_string(cfg.file()).unwrap().contains("addons_move_yes"), "saved in the settings file of this device");
    assert!(!std::fs::read_to_string(d.join(".shale/settings.json")).unwrap_or_default().contains("addons_move_yes"));
}

// spec: ADDON-041
#[test]
fn addon_041_a_journal_without_a_yes_is_asked_and_nothing_is_read_repaired_or_removed_before_the_yes() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-foreign-journal");
    let d = test_dir::TestDir::new("addons-move-foreign-journal");
    put(&d, "Note.md", "# Note\n");
    foreign_journal(&d);
    let mut app = app_on(&d);
    let ctx = egui::Context::default();
    let before = snapshot(&d);
    assert!(before.contains_key("partial.md.shale-move"));
    until(&mut app, &ctx, Phase::Asking);
    let p = app.addons_move.question.clone().unwrap().preview.unwrap();
    assert!(p.interrupted && p.groups.is_empty(), "the question says that a move was interrupted: {p:?}");
    // (the syncs wait for a journal, as they always did)
    assert!(!app.start_sync_with(hermetic()));
    for _ in 0..5 {
        app.addons_move_tick(&ctx);
    }
    assert!(!app.addons_move.running());
    assert_eq!(snapshot(&d), before, "the partial copy and the journal are as they were");
    app.addons_move.not_now();
    app.addons_move_tick(&ctx);
    assert_eq!(snapshot(&d), before, "and after Not now");
    // the yes takes the journal up: its partial copy is removed and the move ends
    app.addons_move_now();
    app.addons_move_tick(&ctx);
    settle(&mut app, &ctx);
    assert!(!journal::interrupted(&d) && !d.join("partial.md.shale-move").exists());
}

// spec: ADDON-041, ADDON-023
#[test]
fn addon_041_an_interrupted_move_after_a_yes_goes_on_without_a_question() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-resume-yes");
    let d = old_vault("addons-move-resume-yes");
    foreign_journal(&d);
    let mut app = app_on(&d);
    say_yes(&mut app);
    let ctx = egui::Context::default();
    app.addons_move_tick(&ctx);
    assert!(app.addons_move.running() && app.modal.is_none() && app.addons_move.question.is_none(), "no question");
    settle(&mut app, &ctx);
    assert!(!journal::interrupted(&d) && !d.join("partial.md.shale-move").exists());
    assert!(d.join("addons/Mail/2026/11/2026-12-01 Hello.md").is_file());
}

// spec: ADDON-041
#[test]
fn addon_041_being_a_known_vault_is_no_yes() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-known");
    let d = old_vault("addons-move-known");
    let mut app = app_on(&d);
    app.cfg.vaults.add(&d);
    app.cfg.remember_vault(d.to_path_buf());
    let ctx = egui::Context::default();
    let before = snapshot(&d);
    until(&mut app, &ctx, Phase::Asking);
    for _ in 0..3 {
        app.addons_move_tick(&ctx);
    }
    assert!(!app.addons_move.running() && app.cfg.addons_move_yes.is_empty());
    assert_eq!(snapshot(&d), before);
}

// spec: ADDON-041, ADDON-027
#[test]
fn addon_041_a_copied_vault_with_the_marker_and_an_interrupted_journal_is_asked_and_a_marker_with_nothing_to_move_asks_nothing() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-copied");
    let d = old_vault("addons-move-copied");
    // a folder that comes from elsewhere: it carries the marker of a move done there, and the journal of one that was interrupted
    let mut data = crate::vault_state::VaultData::load(&d).0;
    data.settings.addons_moved = migrate::MOVE_VERSION;
    data.save().unwrap();
    foreign_journal(&d);
    let mut app = app_on(&d);
    let ctx = egui::Context::default();
    let before = snapshot(&d);
    until(&mut app, &ctx, Phase::Asking);
    for _ in 0..3 {
        app.addons_move_tick(&ctx);
    }
    assert!(!app.addons_move.running(), "the marker is no yes");
    assert!(app.addons_move.question.as_ref().is_some_and(|q| q.preview.as_ref().is_ok_and(|p| p.interrupted)));
    assert_eq!(snapshot(&d), before);
    // the marker and nothing to move and no journal: nothing is asked
    let e = test_dir::TestDir::new("addons-move-marker-only");
    put(&e, "Note.md", "# Note\n");
    let mut data = crate::vault_state::VaultData::load(&e).0;
    data.settings.addons_moved = migrate::MOVE_VERSION;
    data.save().unwrap();
    let mut other = app_on(&e);
    other.addons_move_tick(&ctx);
    assert!(other.addons_move.phase == Phase::Open && other.addons_move.question.is_none() && other.modal.is_none());
    assert!(other.sources_blocked().is_none());
}

// spec: ADDON-041
#[test]
fn addon_041_a_yes_that_cannot_be_saved_moves_nothing_and_says_so() {
    let cfg = crate::config::testing::TestConfig::new("addons-move-unsaved");
    let d = old_vault("addons-move-unsaved");
    let mut app = app_on(&d);
    let ctx = egui::Context::default();
    until(&mut app, &ctx, Phase::Asking);
    let before = snapshot(&d);
    // the folder of the settings file is a file: the settings cannot be written
    let dir = cfg.file().parent().unwrap().to_path_buf();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::write(&dir, "in the way").unwrap();
    app.addons_move_now();
    app.addons_move_tick(&ctx);
    assert!(!app.addons_move.running(), "nothing moves");
    assert_eq!(snapshot(&d), before);
    assert!(!consent::is_given(&app.cfg.addons_move_yes, &d), "the yes is not kept in memory either");
    assert!(app.addons_move.last.as_deref().is_some_and(|l| l.contains("could not be saved")), "{:?}", app.addons_move.last);
    assert!(app.toasts.iter().any(|(t, _)| t.contains("could not be saved")));
    assert!(app.addons_move.phase == Phase::Asking && app.sources_blocked().is_some(), "still asked, still nothing written");
}

// spec: ADDON-041
#[test]
fn addon_041_no_source_may_write_before_the_folder_was_looked_at() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-first-frame");
    let d = test_dir::TestDir::new("addons-move-first-frame");
    put(&d, "Note.md", "# Note\n");
    let mut app = app_on(&d);
    // before the first frame: not looked at yet, so every source and add-on waits and says why
    assert!(app.sources_blocked().is_some_and(|w| w.contains("looking at")), "{:?}", app.sources_blocked());
    assert!(app.archive_folder().is_err(), "the chat archive writes nothing yet");
    // the folder has nothing to move: after the first look nothing is asked and the sources write
    let ctx = egui::Context::default();
    app.addons_move_tick(&ctx);
    assert!(app.sources_blocked().is_none() && !app.archive_folder().is_err_and(|e| e.contains("looking at")));
    assert!(app.modal.is_none());
}

// spec: ADDON-041
#[test]
fn addon_041_the_question_is_a_dialog_and_not_now_changes_nothing_and_is_not_asked_again() {
    use crate::ui_test_support::{poll_until, Headless};
    let _cfg = crate::config::testing::TestConfig::new("addons-move-dialog");
    let d = old_vault("addons-move-dialog");
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    app.sync.git = hermetic();
    app.persist_config = true;
    let mut hl = Headless::new_held();
    poll_until("the question is open", || {
        hl.frame(&mut app, vec![]);
        matches!(app.modal, Some(crate::app::Modal::AddonsMove))
    });
    hl.frames(&mut app, 4);
    let at = hl.find_label(&mut app, "Not now").center();
    hl.click(&mut app, at, egui::PointerButton::Primary);
    assert_eq!(app.addons_move.phase, Phase::Declined);
    hl.frames(&mut app, 5);
    assert!(!matches!(app.modal, Some(crate::app::Modal::AddonsMove)), "not asked again in this session");
    assert!(d.join("Mail/2026-12-01 Hello.md").is_file() && d.join("z_media/2026/11/att.pdf").is_file() && !d.join("addons").exists());
    assert!(app.sources_blocked().is_some());
}

// spec: ADDON-041, ADDON-028, ADDON-023
#[test]
fn addon_041_a_run_that_fails_and_keeps_its_journal_keeps_the_sources_blocked_and_move_now_goes_on_when_the_cause_is_gone() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-failed-run");
    let d = old_vault("addons-move-failed-run");
    // the list of files left over cannot be kept (a folder is in its place): the run ends with an error after it moved, and its journal stays
    let left = crate::device_local::local_dir(&d).join(migrate::retry::FILE);
    std::fs::create_dir_all(&left).unwrap();
    let mut app = app_on(&d);
    say_yes(&mut app);
    let ctx = egui::Context::default();
    app.addons_move_tick(&ctx);
    settle(&mut app, &ctx);
    assert!(journal::interrupted(&d), "the journal of the failed run is kept");
    assert!(app.addons_move.last.as_deref().is_some_and(|l| l.contains("failed")), "{:?}", app.addons_move.last);
    // the vault may be half moved: no source and no add-on writes into it, and Move now goes on
    assert!(app.sources_blocked().is_some_and(|w| w.contains("interrupted") && w.contains("Move now")), "{:?}", app.sources_blocked());
    assert!(app.addons_move.shows_button());
    for _ in 0..3 {
        app.addons_move_tick(&ctx);
    }
    assert!(!app.addons_move.running(), "it does not start again by itself: the yes was given, the cause is not gone");
    std::fs::remove_dir_all(&left).unwrap();
    app.addons_move_now();
    app.addons_move_tick(&ctx);
    assert!(app.addons_move.running(), "Move now goes on with the journal");
    settle(&mut app, &ctx);
    assert!(!journal::interrupted(&d));
    assert!(app.sources_blocked().is_none(), "{:?}", app.sources_blocked());
    assert!(d.join("addons/Mail/2026/11/2026-12-01 Hello.md").is_file());
}

// spec: ADDON-041, ADDON-028
#[test]
fn addon_041_a_start_that_was_refused_runs_later_without_a_second_question_and_nothing_is_written_in_between() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-refused");
    let ctx = egui::Context::default();
    // with a recorded yes
    let d = old_vault("addons-move-refused");
    let mut app = app_on(&d);
    say_yes(&mut app);
    let hold = app.busy.begin(super::addons_move::ADDONS_MOVE, "held by another job").expect("the key is free");
    let before = snapshot(&d);
    for _ in 0..4 {
        app.addons_move_tick(&ctx);
    }
    assert!(!app.addons_move.running() && app.modal.is_none() && app.addons_move.question.is_none(), "refused, and no question");
    assert!(app.sources_blocked().is_some_and(|w| w.contains("as soon as")), "{:?}", app.sources_blocked());
    assert!(app.addons_move.shows_button());
    assert_eq!(snapshot(&d), before, "nothing was written in between");
    drop(hold);
    app.addons_move_tick(&ctx);
    assert!(app.addons_move.running(), "it ran as soon as the key was free");
    settle(&mut app, &ctx);
    assert!(app.sources_blocked().is_none() && d.join("addons/Mail/2026/11/2026-12-01 Hello.md").is_file());
    // with the answer Move: the yes is kept, there is no second question, and it runs later
    let e = old_vault("addons-move-refused-asked");
    let mut other = app_on(&e);
    until(&mut other, &ctx, Phase::Asking);
    let hold = other.busy.begin(super::addons_move::ADDONS_MOVE, "held by another job").expect("the key is free");
    other.addons_move_now();
    for _ in 0..3 {
        other.addons_move_tick(&ctx);
    }
    assert!(consent::is_given(&other.cfg.addons_move_yes, &e) && !other.addons_move.running());
    assert!(other.sources_blocked().is_some() && !e.join("addons").exists());
    drop(hold);
    other.addons_move_tick(&ctx);
    assert!(other.addons_move.running());
    settle(&mut other, &ctx);
    assert!(e.join("addons/Mail/2026/11/2026-12-01 Hello.md").is_file());
}

// spec: ADDON-041
#[test]
fn addon_041_a_click_made_in_another_vault_is_no_yes_for_the_vault_that_is_open_now() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-other-vault");
    let a = old_vault("addons-move-other-vault-a");
    let b = old_vault("addons-move-other-vault-b");
    let mut app = app_on(&a);
    let ctx = egui::Context::default();
    until(&mut app, &ctx, Phase::Asking);
    // Move is clicked, and in the same frame the other vault is opened
    app.addons_move_now();
    app.open_vault(&b);
    until(&mut app, &ctx, Phase::Asking);
    assert!(!consent::is_given(&app.cfg.addons_move_yes, &a) && !consent::is_given(&app.cfg.addons_move_yes, &b), "no yes for either");
    assert!(!app.addons_move.running() && !a.join("addons").exists() && !b.join("addons").exists());
    // a click that names another vault is dropped as well
    app.addons_move.now = Some(app.vault.as_ref().map(|v| v.uid).unwrap().wrapping_add(1));
    app.addons_move_tick(&ctx);
    assert!(app.addons_move.now.is_none() && app.cfg.addons_move_yes.is_empty() && !app.addons_move.running());
}

/// A vault with nothing outside the addons folder, a note that links to a file that moved earlier, and the list of open links that says so.
fn vault_with_open_link(tag: &str, new_there: bool) -> test_dir::TestDir {
    let d = test_dir::TestDir::new(tag);
    put(&d, "Home.md", "# Home\n\n![[old/f.png]]\n");
    if new_there {
        put(&d, "addons/Mail/data/f.png", "f");
    }
    let entry = migrate::open_links::Open { note: "Home.md".into(), old: "old/f.png".into(), new: "addons/Mail/data/f.png".into(), was: "Home.md".into(), cross: false, why: "earlier".into() };
    migrate::open_links::write(&d, &[entry]).unwrap();
    d
}

// spec: ADDON-042, ADDON-041
#[test]
fn addon_042_a_list_of_open_links_that_came_with_a_folder_is_asked_about_and_not_one_byte_changes_before_the_yes() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-open-foreign");
    let d = vault_with_open_link("addons-move-open-foreign", true);
    let mut app = app_on(&d);
    let ctx = egui::Context::default();
    let before = snapshot(&d);
    until(&mut app, &ctx, Phase::Asking);
    let p = app.addons_move.question.clone().unwrap().preview.unwrap();
    assert!(p.groups.is_empty() && !p.interrupted && p.open_links == 1, "having only open links is something to do, and the question says so: {p:?}");
    for _ in 0..5 {
        app.addons_move_tick(&ctx);
    }
    assert!(!app.addons_move.running());
    assert_eq!(snapshot(&d), before, "the list is not acted on without a yes");
    // the yes: the link is followed and the list is gone
    app.addons_move_now();
    app.addons_move_tick(&ctx);
    settle(&mut app, &ctx);
    assert!(std::fs::read_to_string(d.join("Home.md")).unwrap().contains("![[addons/Mail/data/f.png]]"));
    assert!(migrate::open_links::peek(&d).entries.is_empty() && app.addons_move.open_links.is_empty());
}

// spec: ADDON-042
#[test]
fn addon_042_an_open_link_blocks_neither_the_sources_nor_the_sync_and_is_listed_for_settings() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-open-blocks-nothing");
    let d = vault_with_open_link("addons-move-open-blocks-nothing", false);
    let mut app = app_on(&d);
    say_yes(&mut app);
    let ctx = egui::Context::default();
    app.addons_move_tick(&ctx);
    assert!(app.addons_move.running(), "with the yes the entries are tried again at the start");
    settle(&mut app, &ctx);
    // the file is not where the entry says: it is kept, with the reason, and listed
    assert_eq!(app.addons_move.open_links.len(), 1);
    assert!(app.addons_move.open_links[0].why.contains("not there any more"), "{:?}", app.addons_move.open_links);
    assert!(app.addons_move.shows_button());
    assert!(!journal::interrupted(&d));
    assert!(app.sources_blocked().is_none(), "{:?}", app.sources_blocked());
    // (the sync waits for a journal only, and there is none)
    assert!(!journal::interrupted(&d) && !app.addons_move.running());
}

// spec: CFG-095, ADDON-041
#[test]
fn cfg_095_the_yes_of_the_move_survives_a_change_of_another_setting_and_is_merged_entry_by_entry_with_a_list_the_file_changed() {
    let t = crate::config::testing::TestConfig::new("move-yes");
    let vault = old_vault("move-yes-vault");
    let mut app = app_on(&vault);
    app.save_config();
    let root = app.vault.as_ref().map(|v| v.root.clone()).unwrap();
    // another program changes another setting, and nobody has looked
    let edited = std::fs::read_to_string(t.file()).unwrap().replace("toolbar_size = 110", "toolbar_size = 21");
    crate::config::write_private(&t.file(), edited.as_bytes()).unwrap();
    app.addons_move_keep_yes(&root).unwrap();
    assert!(consent::is_given(&app.cfg.addons_move_yes, &root));
    assert_eq!(app.cfg.toolbar_size, 21, "their change is taken in");
    assert!(consent::is_given(&crate::config::Config::load().0.addons_move_yes, &root), "the yes is in the file");
    // another program set the list of the yes itself: the list is merged entry by entry (CFG-095, `addons_move_yes` by the text), so its entry and the yes of this
    // device both stay, and the entry it removed goes
    let other = std::env::temp_dir().join("cfg095-another-vault");
    let mut theirs = crate::config::Config::load().0;
    theirs.addons_move_yes = vec!["elsewhere".into()];
    crate::config::write_private(&t.file(), crate::config::text::to_toml(&theirs).as_bytes()).unwrap();
    // the break: in `config/merge.rs` take `addons_move_yes` out of `LISTS` (the list is then one value, the file's, and the yes is an error)
    app.addons_move_keep_yes(&other).unwrap();
    let file = crate::config::Config::load().0.addons_move_yes;
    assert!(consent::is_given(&file, &other) && file.contains(&"elsewhere".to_string()), "both entries are in the file: {file:?}");
    assert!(!consent::is_given(&file, &root), "the entry the other program removed goes");
}

// spec: VAULT-072
#[test]
fn vault_072_the_move_of_the_source_folders_does_not_start_while_a_move_runs() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-beside-a-move");
    let d = test_dir::TestDir::new("addons-move-beside-a-move");
    put(&d, "Note.md", "# Note\n");
    let mut app = app_on(&d);
    let ctx = egui::Context::default();
    app.addons_move_tick(&ctx);
    app.start_rename(Path::new("Note.md"), "Other").unwrap();
    assert!(!app.addons_move_start(true), "the files are on their way");
    app.finish_move_job();
    assert!(app.addons_move_start(true), "and afterwards it starts");
    settle(&mut app, &ctx);
}
