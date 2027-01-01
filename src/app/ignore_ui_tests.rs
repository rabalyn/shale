//! The ignore-rules editor and the push check in the window (#836, SYNC-088…SYNC-095, ZAM-011, ZAM-082).

use super::*;
use crate::app::Options;
use crate::git::Git;
use crate::gitsync;
use std::ffi::OsString;
use std::time::{Duration, Instant};

fn hermetic() -> Git {
    let env = [("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_COUNT", "1"), ("GIT_CONFIG_KEY_0", "init.defaultBranch"), ("GIT_CONFIG_VALUE_0", "main")];
    let mut git = Git { program: "git".into(), env: env.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect() };
    crate::git::hide_lfs(&mut git);
    git
}

fn run(git: &Git, dir: &Path, args: &[&str]) -> String {
    let o = std::process::Command::new("git").arg("-C").arg(dir).args(args).envs(git.env.iter().cloned()).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// A vault with a bare remote, an address book and a note, open in the window.
fn app_with_remote(tag: &str) -> (ShaleApp, test_dir::TestDir, std::path::PathBuf, std::path::PathBuf, Git) {
    let root = test_dir::TestDir::new(tag);
    let git = hermetic();
    let remote = root.join("remote.git");
    std::fs::create_dir_all(&remote).unwrap();
    run(&git, &remote, &["init", "--quiet", "--bare"]);
    let v = root.join("vault");
    std::fs::create_dir_all(v.join("Adressbuch")).unwrap();
    crate::fsutil::write_atomic(&v.join("Note.md"), b"hi\n").unwrap();
    crate::fsutil::write_atomic(&v.join("Adressbuch/Max.md"), b"---\ntype: person\n---\nMax\n").unwrap();
    gitsync::connect(crate::git::TreeGuard::shared_test(), &git, &v, remote.to_str().unwrap()).unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(v.clone()), view: None, keys: None }, false);
    app.sync.git = git.clone();
    (app, root, v, remote, git)
}

fn wait(app: &mut ShaleApp) {
    let ctx = egui::Context::default();
    let end = Instant::now() + test_dir::HANG_GUARD;
    while app.sync.running() || app.sync.ignore.running() {
        assert!(Instant::now() < end, "the job did not finish");
        std::thread::sleep(Duration::from_millis(10));
        app.sync_tick(&ctx);
    }
}

fn page(app: &mut ShaleApp) -> Vec<String> {
    fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
            _ => {}
        }
    }
    let ctx = egui::Context::default();
    let mut texts = vec![];
    for i in 0..3 {
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 1400.0))), time: Some(f64::from(i) * 0.05), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.ignore_settings_ui(ui));
        });
        out.textures_delta.clear();
        texts.clear();
        out.shapes.iter().for_each(|c| collect(&c.shape, &mut texts));
        app.sync_tick(&ctx);
    }
    texts
}

fn has(texts: &[String], part: &str) -> bool {
    texts.iter().any(|t| t.contains(part))
}

// spec: SYNC-088
#[test]
fn the_editor_adds_and_removes_rules_in_the_file() {
    let (mut app, _root, v, _remote, _git) = app_with_remote("ignore-ui-edit");
    crate::fsutil::write_atomic(&v.join(".gitignore"), b"# mine\n*.log\n").unwrap();
    let rules = app.ignore_sources().rules();
    app.ignore_apply(vec![Act::AddOwn("*.tmp".into()), Act::AddFolder("Adressbuch".into())], &v, &rules);
    let text = ignore::read_raw(&v).unwrap();
    assert_eq!(text, "# mine\n*.log\n*.tmp\n/Adressbuch/\n");
    // a rule that cannot be one says why and changes nothing
    app.ignore_apply(vec![Act::AddOwn("# hello".into())], &v, &rules);
    assert!(app.sync.ignore.message.as_ref().is_some_and(|(m, ok)| !ok && m.contains("comment")), "{:?}", app.sync.ignore.message);
    assert_eq!(ignore::read_raw(&v).unwrap(), text);
    // the file is read again before a change: a line written by hand in between stays
    crate::fsutil::write_atomic(&v.join(".gitignore"), format!("{text}by-hand/\n").as_bytes()).unwrap();
    app.ignore_apply(vec![Act::RemoveOwn("*.tmp".into())], &v, &rules);
    assert_eq!(ignore::read_raw(&v).unwrap(), "# mine\n*.log\n/Adressbuch/\nby-hand/\n");
    // the page shows the rules
    let texts = page(&mut app);
    assert!(has(&texts, "What is not synced") && has(&texts, "/Adressbuch/") && has(&texts, "by-hand/"), "{texts:?}");
}

// spec: SYNC-091
#[test]
fn show_files_lists_what_a_rule_matches_in_a_job() {
    let (mut app, _root, v, _remote, _git) = app_with_remote("ignore-ui-preview");
    let rules = app.ignore_sources().rules();
    app.ignore_apply(vec![Act::Preview("/Adressbuch/".into())], &v, &rules);
    wait(&mut app);
    let p = app.sync.ignore.preview.clone().unwrap().unwrap();
    assert_eq!((p.total, p.matched), (1, vec!["Adressbuch/Max.md".to_string()]));
    let texts = page(&mut app);
    assert!(has(&texts, "1 file(s) match") && has(&texts, "Adressbuch/Max.md"), "{texts:?}");
}

// spec: SYNC-090
#[test]
fn the_raw_editor_saves_the_text_as_it_is() {
    let (mut app, _root, v, _remote, _git) = app_with_remote("ignore-ui-raw");
    let rules = app.ignore_sources().rules();
    app.ignore_apply(vec![Act::RawOpen], &v, &rules);
    assert_eq!(app.sync.ignore.raw.as_deref(), Some(""));
    let texts = page(&mut app);
    assert!(has(&texts, "Save") && has(&texts, "Cancel"), "{texts:?}");
    app.ignore_apply(vec![Act::RawSave("# by hand\n\n*.zip\n!a.zip\n".into())], &v, &rules);
    assert_eq!(ignore::read_raw(&v).unwrap(), "# by hand\n\n*.zip\n!a.zip\n");
    assert!(app.sync.ignore.raw.is_none());
    app.ignore_apply(vec![Act::RawOpen, Act::RawCancel], &v, &rules);
    assert!(app.sync.ignore.raw.is_none());
}

// spec: SYNC-092, SYNC-095, ZAM-082
#[test]
fn a_blocked_push_is_listed_and_push_anyway_lets_it_go() {
    let (mut app, _root, v, remote, git) = app_with_remote("ignore-ui-blocked");
    // the person turned Shale's rule for the address book off: its notes would be synced
    let mut d = ignore::Doc::default();
    d.ensure_block(&app.ignore_sources().rules());
    d.set_on("/Adressbuch/", false);
    ignore::write(crate::git::TreeGuard::shared_test(), &v, &d).unwrap();
    app.start_sync();
    wait(&mut app);
    let blocked = app.sync.last_report.clone().unwrap().blocked;
    assert_eq!(blocked.len(), 1, "{blocked:?}");
    assert!(app.toasts.iter().any(|(t, _)| t.contains("stay on this computer")), "{:?}", app.toasts);
    assert!(matches!(&app.sync.last, Some((_, Ok(s))) if s.contains("stay on this computer")), "{:?}", app.sync.last);
    let texts = page(&mut app);
    assert!(has(&texts, "Waiting for your check") && has(&texts, "Adressbuch/Max.md") && has(&texts, "Push anyway (I checked)") && has(&texts, "Exclude them"), "{texts:?}");
    assert!(!run(&git, &remote, &["ls-tree", "-r", "--name-only", "main"]).contains("Adressbuch"), "the held file was not sent");

    let rules = app.ignore_sources().rules();
    app.ignore_apply(vec![Act::PushAnyway], &v, &rules);
    wait(&mut app);
    assert!(app.sync.last_report.clone().unwrap().pushed);
    assert!(run(&git, &remote, &["ls-tree", "-r", "--name-only", "main"]).contains("Adressbuch/Max.md"));
}

// spec: SYNC-092, ZAM-082
#[test]
fn exclude_turns_shales_rule_back_on_and_the_rest_goes_to_the_remote() {
    let (mut app, _root, v, remote, git) = app_with_remote("ignore-ui-exclude");
    let mut d = ignore::Doc::default();
    d.ensure_block(&app.ignore_sources().rules());
    d.set_on("/Adressbuch/", false);
    ignore::write(crate::git::TreeGuard::shared_test(), &v, &d).unwrap();
    app.start_sync();
    wait(&mut app);
    assert_eq!(app.sync.last_report.clone().unwrap().blocked.len(), 1);
    let rules = app.ignore_sources().rules();
    app.ignore_apply(vec![Act::Exclude], &v, &rules);
    wait(&mut app);
    assert!(ignore::read_raw(&v).unwrap().contains("\n/Adressbuch/\n"), "{}", ignore::read_raw(&v).unwrap());
    let r = app.sync.last_report.clone().unwrap();
    assert!(r.pushed && r.blocked.is_empty(), "{r:?}");
    let files = run(&git, &remote, &["ls-tree", "-r", "--name-only", "main"]);
    assert!(files.contains("Note.md") && !files.contains("Adressbuch"), "{files}");
}

// spec: SYNC-140, SYNC-092
#[cfg(target_os = "linux")]
#[test]
fn sync_140_exclude_writes_no_rule_for_a_file_whose_name_is_not_text_and_it_stays_in_the_list() {
    let (mut app, _root, v, _remote, _git) = app_with_remote("ignore-ui-exclude-bytes");
    let mut d = ignore::Doc::default();
    d.ensure_block(&app.ignore_sources().rules());
    d.set_on("/Adressbuch/", false);
    ignore::write(crate::git::TreeGuard::shared_test(), &v, &d).unwrap();
    let odd = crate::git::names::path_of(b"Pers\xe9.md").unwrap();
    std::fs::write(v.join(&odd), "---\ntype: person\n---\nMax\n").unwrap();
    app.start_sync();
    wait(&mut app);
    assert_eq!(app.sync.last_report.clone().unwrap().blocked.len(), 2, "the address book and the odd note");
    let rules = app.ignore_sources().rules();
    // the break: in `exclude_blocked` take the `partition(guard::excludable)` out (a rule `/Pers?.md` is written from the lossy name, which matches nothing, and the file is dropped from the list as if done)
    app.ignore_apply(vec![Act::Exclude], &v, &rules);
    wait(&mut app);
    let raw = ignore::read_raw(&v).unwrap();
    assert!(raw.contains("\n/Adressbuch/\n") && !raw.contains("Pers"), "{raw}");
    let r = app.sync.last_report.clone().unwrap();
    assert!(r.blocked.len() == 1 && r.blocked[0].at == odd, "{r:?}");
    assert!(app.sync.ignore.message.as_ref().is_some_and(|(m, _)| m.contains("not text") && m.contains("Push anyway")), "{:?}", app.sync.ignore.message);
}

// spec: SYNC-093
#[test]
fn files_that_are_tracked_and_ignored_are_listed_and_stop_tracking_asks_first() {
    let (mut app, _root, v, _remote, git) = app_with_remote("ignore-ui-tracked");
    app.start_sync();
    wait(&mut app);
    // the person checked the address book and let it go (SYNC-095)
    let rules = app.ignore_sources().rules();
    app.ignore_apply(vec![Act::PushAnyway], &v, &rules);
    wait(&mut app);
    assert!(run(&git, &v, &["ls-files"]).contains("Adressbuch/Max.md"), "the address book was synced before any rule");
    // the rule comes later
    app.ignore_apply(vec![Act::AddMissing], &v, &rules);
    // the page looks the files up in a job, then lists them
    let _ = page(&mut app);
    wait(&mut app);
    let texts = page(&mut app);
    assert!(has(&texts, "Tracked, and ignored now") && has(&texts, "Adressbuch/Max.md") && has(&texts, "Stop tracking these files"), "{texts:?}");
    app.ignore_apply(vec![Act::AskUntrack], &v, &rules);
    let texts = page(&mut app);
    assert!(has(&texts, "stays in the remote's history") || has(&texts, "stays in the remote"), "{texts:?}");
    assert!(run(&git, &v, &["ls-files"]).contains("Adressbuch/Max.md"), "nothing happens before the answer");
    app.ignore_apply(vec![Act::Untrack], &v, &rules);
    wait(&mut app);
    assert!(!run(&git, &v, &["ls-files"]).contains("Adressbuch"));
    assert!(v.join("Adressbuch/Max.md").exists());
}

// spec: DATA-032, SYNC-090
#[test]
fn data_032_the_raw_editor_keeps_the_text_when_the_file_changed_while_it_was_open_and_does_not_open_a_file_that_cannot_be_read() {
    let (mut app, _root, v, _remote, _git) = app_with_remote("ignore-ui-raw-changed");
    let rules = app.ignore_sources().rules();
    crate::fsutil::write_atomic(&v.join(".gitignore"), b"*.log\n").unwrap();
    app.ignore_apply(vec![Act::RawOpen], &v, &rules);
    assert_eq!(app.sync.ignore.raw.as_deref(), Some("*.log\n"));
    // another program saves meanwhile (a plain edit, no fault needed)
    crate::fsutil::write_atomic(&v.join(".gitignore"), b"*.log\n*.tmp\n").unwrap();
    // the break: in `git::ignore::write_raw` delete the `if now != opened { return Err(...) }` check: the text of the editor replaces theirs (passing `&text` twice would still refuse, the file differs from it)
    app.ignore_apply(vec![Act::RawSave("*.log\nmine\n".into())], &v, &rules);
    assert_eq!(ignore::read_raw(&v).unwrap(), "*.log\n*.tmp\n", "their version is whole");
    assert!(app.sync.ignore.raw.is_some(), "the text stays in the editor");
    assert!(app.sync.ignore.message.as_ref().is_some_and(|(m, ok)| !ok && m.contains("Nothing was saved")), "{:?}", app.sync.ignore.message);
    // a file that cannot be read does not open as an empty one
    app.ignore_apply(vec![Act::RawCancel], &v, &rules);
    std::fs::write(v.join(".gitignore"), b"caf\xe9\n").unwrap();
    // the break: in `Act::RawOpen` use `ignore::read_raw(root).unwrap_or_default()` again: the editor opens with an empty text
    app.ignore_apply(vec![Act::RawOpen], &v, &rules);
    assert!(app.sync.ignore.raw.is_none(), "not opened");
    assert!(app.sync.ignore.message.as_ref().is_some_and(|(m, ok)| !ok && m.contains("could not be read")), "{:?}", app.sync.ignore.message);
    assert_eq!(std::fs::read(v.join(".gitignore")).unwrap(), b"caf\xe9\n");
    // a file that nobody changed while the editor was open is saved
    std::fs::write(v.join(".gitignore"), b"*.log\n").unwrap();
    app.ignore_apply(vec![Act::RawOpen], &v, &rules);
    // the break: in `Act::RawOpen` do not set `raw_opened` (it stays empty): the file differs from "" and the save is refused
    app.ignore_apply(vec![Act::RawSave("*.log\nmine\n".into())], &v, &rules);
    assert_eq!(ignore::read_raw(&v).unwrap(), "*.log\nmine\n", "{:?}", app.sync.ignore.message);
    assert!(app.sync.ignore.raw.is_none(), "the editor is closed");
}

// spec: SYNC-144, SYNC-093
#[cfg(unix)]
#[test]
fn sync_144_stop_tracking_that_git_did_not_do_is_said_in_the_error_style_and_the_list_is_read_again() {
    let (mut app, root, v, _remote, git) = app_with_remote("ignore-ui-untrack-honest");
    app.start_sync();
    wait(&mut app);
    let rules = app.ignore_sources().rules();
    app.ignore_apply(vec![Act::PushAnyway], &v, &rules);
    wait(&mut app);
    app.ignore_apply(vec![Act::AddMissing], &v, &rules);
    let _ = page(&mut app);
    wait(&mut app);
    assert!(has(&page(&mut app), "Adressbuch/Max.md"), "the file is listed");
    // a git that does nothing for `rm --cached` and says nothing
    let script = root.join("no-rm");
    crate::test_exec::write_script(&script, "#!/bin/sh\ncase \" $* \" in\n  *\" rm --cached \"*) exit 0;;\nesac\nexec git \"$@\"\n");
    app.sync.git = Git { program: script, env: git.env.clone() };
    app.ignore_apply(vec![Act::Untrack], &v, &rules);
    wait(&mut app);
    // the break: in `ignore::stop_tracking` take the look-up with `ls-files` out and answer `Ok(files.len())`: the message says "1 file(s) are not tracked any more" while git tracks the file
    let (said, ok) = app.sync.ignore.message.clone().expect("the button says what happened");
    assert!(!ok && said.contains("still tracks 1 of the 1 file(s)") && said.contains("“Adressbuch/Max.md”"), "{said}");
    assert!(run(&git, &v, &["ls-files"]).contains("Adressbuch/Max.md") && v.join("Adressbuch/Max.md").exists(), "git tracks it still, and it is in the vault");
    assert!(app.sync.ignore.tracked.is_none(), "the list is read again");
}

// spec: SYNC-146
#[test]
fn sync_146_the_ignore_editor_writes_nothing_while_another_job_has_the_lock_and_keeps_what_was_typed() {
    let (mut app, _root, v, _remote, _git) = app_with_remote("ignore-ui-busy");
    crate::fsutil::write_atomic(&v.join(".gitignore"), b"# mine\n*.log\n").unwrap();
    let rules = app.ignore_sources().rules();
    let before = ignore::read_raw(&v).unwrap();
    app.sync.ignore.new_rule = "*.tmp".into();
    app.sync.ignore.raw = Some("# typed by hand\n*.zip\n".into());
    let other = app.sync.tree.try_hold().expect("the lock is free");
    // the break: in `try_ignore_edit` and the arm of `RawSave` write without `try_hold_sync_tree`
    app.ignore_apply(vec![Act::AddOwn("*.tmp".into()), Act::RawSave("# typed by hand\n*.zip\n".into())], &v, &rules);
    assert_eq!(ignore::read_raw(&v).unwrap(), before, "nothing was written while the other job had the lock");
    assert!(app.sync.ignore.message.as_ref().is_some_and(|(m, ok)| !ok && m.contains("in use")), "{:?}", app.sync.ignore.message);
    assert_eq!(app.sync.ignore.new_rule, "*.tmp", "the typed rule stays in its field");
    assert_eq!(app.sync.ignore.raw.as_deref(), Some("# typed by hand\n*.zip\n"), "and the typed file stays in its editor");
    drop(other);
    app.ignore_apply(vec![Act::AddOwn("*.tmp".into())], &v, &rules);
    assert_eq!(ignore::read_raw(&v).unwrap(), "# mine\n*.log\n*.tmp\n", "written once, when the lock is free");
    assert!(app.sync.ignore.new_rule.is_empty());
    // the raw editor saves only over the text it was opened with (#1433): it is opened again on the file with the rule that was just added
    app.ignore_apply(vec![Act::RawOpen], &v, &rules);
    app.sync.ignore.raw = Some("# typed by hand\n*.zip\n".into());
    app.ignore_apply(vec![Act::RawSave("# typed by hand\n*.zip\n".into())], &v, &rules);
    assert_eq!(ignore::read_raw(&v).unwrap(), "# typed by hand\n*.zip\n");
    assert!(app.sync.ignore.raw.is_none());
}

// spec: SYNC-146
#[test]
fn sync_146_push_anyway_and_exclude_change_nothing_while_another_job_has_the_lock() {
    let (mut app, _root, v, remote, git) = app_with_remote("ignore-ui-busy-push");
    let mut d = ignore::Doc::default();
    d.ensure_block(&app.ignore_sources().rules());
    d.set_on("/Adressbuch/", false);
    ignore::write(crate::git::TreeGuard::shared_test(), &v, &d).unwrap();
    app.start_sync();
    wait(&mut app);
    assert_eq!(app.sync.last_report.clone().unwrap().blocked.len(), 1);
    let rules = app.ignore_sources().rules();
    let (rules_before, checked_before) = (ignore::read_raw(&v).unwrap(), std::fs::read(v.join(".shale/push-checked.json")).ok());
    let other = app.sync.tree.try_hold().expect("the lock is free");
    // the break: in `push_anyway` call `guard::approve` without `try_hold_sync_tree`
    app.ignore_apply(vec![Act::PushAnyway, Act::Exclude], &v, &rules);
    assert_eq!(ignore::read_raw(&v).unwrap(), rules_before);
    assert_eq!(std::fs::read(v.join(".shale/push-checked.json")).ok(), checked_before, "no file was marked as checked");
    assert_eq!(app.sync.last_report.clone().unwrap().blocked.len(), 1, "the files are still held back, and the buttons stay");
    assert!(app.sync.ignore.message.as_ref().is_some_and(|(m, ok)| !ok && m.contains("in use")), "{:?}", app.sync.ignore.message);
    assert!(!app.sync.running(), "no sync was started on the way");
    drop(other);
    app.ignore_apply(vec![Act::PushAnyway], &v, &rules);
    wait(&mut app);
    assert!(app.sync.last_report.clone().unwrap().pushed);
    assert!(run(&git, &remote, &["ls-tree", "-r", "--name-only", "main"]).contains("Adressbuch/Max.md"));
}

// spec: SYNC-161, SYNC-089
#[test]
fn sync_161_the_default_ignore_rules_are_not_written_while_the_files_are_busy() {
    let (mut app, _root, v, _remote, _git) = app_with_remote("ignore-busy");
    let file = v.join(".gitignore");
    let _ = std::fs::remove_file(&file);
    app.sync.tree_wait = Some(Duration::from_millis(50));
    let lock = app.sync.tree.try_hold().expect("the files are free");
    app.apply_default_ignore_rules();
    assert!(!file.exists(), "nothing was written");
    assert!(app.toasts.iter().any(|(m, _)| *m == crate::i18n::tr("templates-tree-busy")), "{:?}", app.toasts);
    drop(lock);
    app.apply_default_ignore_rules();
    assert!(std::fs::read_to_string(&file).unwrap().contains(crate::git::ignore::BEGIN));
}

fn sign(app: &mut ShaleApp) -> Vec<String> {
    let ctx = egui::Context::default();
    let mut texts = vec![];
    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 200.0))), ..Default::default() };
    let mut out = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.held_sign(ui));
    });
    out.textures_delta.clear();
    for s in &out.shapes {
        if let egui::Shape::Text(t) = &s.shape {
            texts.push(t.galley.text().to_string());
        }
    }
    texts
}

fn told(app: &ShaleApp) -> usize {
    app.toasts.iter().filter(|(t, _)| t.contains("stay on this computer")).count()
}

// spec: NOTIF-184, NOTIF-185
#[test]
fn notif_184_a_held_file_is_told_once_and_the_part_of_the_bell_and_the_sign_go_when_it_is_sent() {
    let (mut app, _root, v, _remote, _git) = app_with_remote("held-told");
    crate::fsutil::write_atomic(&v.join("Note.md"), b"see [[Max]]\n").unwrap();
    app.rescan();
    app.start_sync();
    wait(&mut app);
    assert_eq!(app.held_count(), 1, "{:?}", app.sync.last_report);
    assert_eq!(told(&app), 1, "{:?}", app.toasts);
    assert_eq!(app.sync.held_links, vec![(std::path::PathBuf::from("Adressbuch/Max.md"), std::path::PathBuf::from("Note.md"))]);
    app.start_sync();
    wait(&mut app);
    assert_eq!(told(&app), 1, "not at every sync: {:?}", app.toasts);
    app.open(std::path::Path::new("Note.md"), false);
    assert!(!has(&sign(&mut app), "stays on this computer"));
    app.open(std::path::Path::new("Adressbuch/Max.md"), false);
    assert!(has(&sign(&mut app), "stays on this computer"));
    let rules = app.ignore_sources().rules();
    app.ignore_apply(vec![Act::PushAnyway], &v, &rules);
    wait(&mut app);
    assert_eq!(app.held_count(), 0);
    assert!(!has(&sign(&mut app), "stays on this computer"));
}

// spec: SYNC-240, SYNC-241
#[test]
fn sync_240_the_switch_sends_the_private_notes_and_turns_off_the_rules_only_when_ticked() {
    let (mut app, _root, v, remote, git) = app_with_remote("held-switch");
    let mut d = ignore::Doc::default();
    d.ensure_block(&app.ignore_sources().rules());
    ignore::write(crate::git::TreeGuard::shared_test(), &v, &d).unwrap();
    app.own_server_on(&v, false);
    wait(&mut app);
    let files = run(&git, &remote, &["ls-tree", "-r", "--name-only", "main"]);
    assert!(crate::git::own_server::is_on(&v) && !files.contains("Adressbuch"), "the rules stay unless ticked: {files}");
    app.own_server_on(&v, true);
    wait(&mut app);
    assert!(run(&git, &remote, &["ls-tree", "-r", "--name-only", "main"]).contains("Adressbuch/Max.md"));
    app.own_server_off(&v);
    assert!(!crate::git::own_server::is_on(&v));
}
