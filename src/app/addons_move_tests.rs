//! The move in the window (ADDON-020, ADDON-023, ADDON-027 to ADDON-030, ADDON-008): it starts when a vault is opened, as a
//! task; the syncs and the sources wait; the open tabs, the settings, the marker and the history follow.

use super::{Options, ShaleApp, View};
use crate::addons::migrate::{self, journal};
use crate::gitsync::history::{self, Reason};
use crate::gitsync::Git;
use eframe::egui;
use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

const MAIL: &str = "---\ntype: email\nsubject: \"Hello\"\ndate: 2026-11-30 10:00\nimported: 2026-12-01\n---\n\n# Hello\n\n![[z_media/2026/11/att.pdf]]\n";

fn hermetic() -> Git {
    let env = [("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_COUNT", "1"), ("GIT_CONFIG_KEY_0", "init.defaultBranch"), ("GIT_CONFIG_VALUE_0", "main")];
    let mut git = Git { program: "git".into(), env: env.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect() };
    crate::gitsync::hide_lfs(&mut git);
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

/// Frames until the move has ended.
fn settle(app: &mut ShaleApp, ctx: &egui::Context) {
    let t = Instant::now();
    while app.addons_move.running() {
        assert!(t.elapsed() < Duration::from_secs(30), "the move did not end");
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
    app.addons_move.now = true;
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
    let ctx = egui::Context::default();
    assert!(!app.start_sync_with(hermetic()), "no sync while a journal is left");
    app.addons_move_tick(&ctx);
    assert!(app.addons_move.running(), "an interrupted run resumes at the start, though the plan is empty");
    settle(&mut app, &ctx);
    assert!(!journal::interrupted(&d));
}

// spec: ADDON-023
#[test]
fn addon_023_in_a_vault_with_git_the_move_is_one_commit_of_all_moved_paths_data_files_included() {
    let _cfg = crate::config::testing::TestConfig::new("addons-move-history");
    let d = old_vault("addons-move-history");
    assert!(std::process::Command::new("git").arg("-C").arg(&*d).args(["init", "--quiet"]).envs(hermetic().env.iter().cloned()).status().unwrap().success());
    crate::gitsync::known::trust(&d).unwrap();
    let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&*d).args(["-c", "user.name=T", "-c", "user.email=t@t"]).args(args).envs(hermetic().env.iter().cloned()).status().unwrap().success());
    git(&["add", "-A"]);
    git(&["commit", "--quiet", "-m", "before"]);
    let mut app = app_on(&d);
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
    let mut hl = Headless::new();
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
