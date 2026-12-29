//! The window's side of the import of saved web pages: a request of the browser to change the clip target is
//! applied by Shale, the one writer of the settings (CLIP-062, CLIP-063).

use super::{Options, ShaleApp};
use crate::clip::{receive, vault_id};
use crate::config::testing::TestConfig;
use crate::ui_test_support::{poll_until, Headless};
use std::path::Path;
use test_dir::TestDir;

pub(super) struct W {
    pub(super) app: ShaleApp,
    pub(super) hl: Headless,
    pub(super) spool: std::path::PathBuf,
    pub(super) a: std::path::PathBuf,
    pub(super) b: std::path::PathBuf,
    _dir: TestDir,
    _config: TestConfig,
}

/// The window's jobs end before the fields go: `app` drops before `_dir`, and a job still running (the file
/// history writes `.shale/history-id` into a vault) made the folder again after `TestDir` removed it (DEV-055, #898).
impl Drop for W {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.hl.settle(&mut self.app);
        }
    }
}

impl W {
    /// A window that knows two vaults and has its own spool and settings file.
    pub(super) fn new(tag: &str) -> W {
        let config = TestConfig::new(tag);
        let dir = TestDir::new(&format!("clip-window-{tag}"));
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::create_dir(&a).unwrap();
        std::fs::create_dir(&b).unwrap();
        // the clips are written at once, without the Import dialog (CLIP-071)
        for vault in [&a, &b] {
            std::fs::create_dir_all(vault.join(".shale")).unwrap();
            std::fs::write(vault.join(".shale").join("settings.json"), r#"{"clipper":{"show_import_dialog":false}}"#).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(a.clone()), view: None, keys: None }, false);
        app.persist_config = true;
        app.cfg.vaults.add(&b);
        app.cfg.vaults.add(&a);
        let spool = dir.join("spool");
        app.clip_import.spool = Some(spool.clone());
        let (a, b) = (crate::known_vaults::canonical(&a), crate::known_vaults::canonical(&b));
        let mut w = W { app, hl: Headless::new_held(), spool, a, b, _dir: dir, _config: config };
        w.app.save_config();
        w.hl.settle(&mut w.app);
        w
    }

    pub(super) fn clip(&mut self, title: &str) {
        let text = format!(r#"{{"version":1,"scope":"page","url":"https://e.org/x","title":"{title}","html":"<p>hello</p>"}}"#);
        receive(&self.spool, text.as_bytes()).unwrap();
        self.app.clip_import.look_now();
    }

    fn ask(&mut self, vault: &Path, folder: &str, rev: u64) {
        let text = format!(r#"{{"version":1,"type":"set_target","vault":"{}","folder":"{folder}","rev":{rev}}}"#, vault_id(vault));
        receive(&self.spool, text.as_bytes()).unwrap();
        self.app.clip_import.look_now();
    }

    fn spooled_files(&self) -> usize {
        std::fs::read_dir(&self.spool).map_or(0, |d| d.flatten().filter(|e| e.path().is_file()).count())
    }

    /// Frames until the spool holds no request and the import is done.
    pub(super) fn until_handled(&mut self) {
        poll_until("the request is handled", || {
            self.hl.frame(&mut self.app, vec![]);
            !self.app.clip_import.running() && std::fs::read_dir(&self.spool).map_or(true, |d| d.flatten().all(|e| e.path().is_dir()))
        });
    }

    fn said(&self, part: &str) -> bool {
        self.app.toasts.iter().any(|(t, _)| t.contains(part))
    }
}

impl W {
    /// One more look at the spool: frames until an import started and its result was taken.
    fn scan(&mut self) {
        self.app.clip_import.look_now();
        let mut started = false;
        poll_until("the import ran again", || {
            self.hl.frame(&mut self.app, vec![]);
            started |= self.app.clip_import.running();
            started && !self.app.clip_import.running()
        });
    }

    fn said_count(&self, part: &str) -> usize {
        self.app.toasts.iter().filter(|(t, _)| t.contains(part)).count()
    }
}

// spec: ADDON-006, CLIP-009
#[test]
fn addon_006_the_refusal_of_the_clip_folder_is_said_once_per_value_not_at_every_spool_scan() {
    const WAITS: &str = "Saved web pages wait in the spool";
    let mut w = W::new("refusal-once");
    let a = w.a.clone();
    // a clip folder that leaves the addons folder: the clip stays in the spool
    w.app.cfg.clipper.change(a.clone(), "../x".into());
    w.app.save_config();
    w.clip("One");
    w.scan();
    assert_eq!(w.said_count(WAITS), 1, "{:?}", w.app.toasts);
    assert!(w.said("the clip folder can't be used"), "{:?}", w.app.toasts);
    // more scans while the setting stays bad say nothing again, and the clip still waits
    for _ in 0..3 {
        w.scan();
    }
    assert_eq!(w.said_count(WAITS), 1, "{:?}", w.app.toasts);
    assert_eq!(w.spooled_files(), 1);
    // another bad value is a new thing to say, once
    w.app.cfg.clipper.change(a, "/x".into());
    w.app.save_config();
    w.scan();
    w.scan();
    assert_eq!(w.said_count(WAITS), 2, "{:?}", w.app.toasts);
    assert!(w.said("not a full path"), "{:?}", w.app.toasts);
    assert_eq!(w.spooled_files(), 1);
}

// spec: CLIP-062, CLIP-058, CLIP-066
#[test]
fn clip_062_the_window_applies_a_request_of_the_browser_raises_the_revision_and_saves_the_settings() {
    let mut w = W::new("apply");
    assert_eq!(w.app.cfg.clipper.rev, 0);
    {
        let b = w.b.clone();
        w.ask(&b, "Web/Clips", 0);
    }
    w.until_handled();
    assert_eq!((w.app.cfg.clipper.vault_path(&w.app.cfg.vaults), w.app.cfg.clipper.folder().to_string(), w.app.cfg.clipper.rev), (Some(w.b.clone()), "Web/Clips".into(), 1));
    assert!(w.said("The browser changed the clip target to b, folder Web/Clips"), "{:?}", w.app.toasts);
    // the file of the settings has it (the host reads the file, never the window)
    let view = crate::clip::read_target(crate::config::config_path().as_deref());
    assert_eq!(view.rev, 1);
    let target = view.target.unwrap();
    assert_eq!((target.vault.name.as_str(), target.folder.as_str(), target.missing), ("b", "Web/Clips", false));
    // nothing of it is in either vault
    for vault in [&w.a, &w.b] {
        assert!(!vault.join(".shale").join("clipper.json").exists());
    }
}

// spec: CLIP-063
#[test]
fn clip_063_the_window_drops_a_stale_request_with_a_message_and_changes_nothing() {
    let mut w = W::new("stale");
    {
        let b = w.b.clone();
        w.ask(&b, "Web", 5);
    }
    w.until_handled();
    assert_eq!(w.app.cfg.clipper, crate::clip::ClipperConfig::default());
    assert!(w.said("A change of the clip target from the browser was dropped: the clip target was changed in Shale"), "{:?}", w.app.toasts);
    // it is not retried: the spool is empty and nothing comes back
    w.hl.frames(&mut w.app, 3);
    assert_eq!(std::fs::read_dir(&w.spool).unwrap().flatten().filter(|e| e.path().is_file()).count(), 0);
    // an unknown vault and a bad folder are dropped the same way
    let other = TestDir::new("clip-window-other");
    w.ask(other.path(), "Web", 0);
    w.until_handled();
    assert!(w.said("the vault is not one of the known vaults"), "{:?}", w.app.toasts);
    {
        let b = w.b.clone();
        w.ask(&b, "../Web", 0);
    }
    w.until_handled();
    assert!(w.said("the clip folder can't be used"), "{:?}", w.app.toasts);
    assert_eq!(w.app.cfg.clipper, crate::clip::ClipperConfig::default());
}

// spec: CLIP-067
#[test]
fn clip_067_the_import_is_a_task_that_is_listed_while_it_runs_refuses_a_second_and_is_gone_with_its_result() {
    use super::clip_import::CLIP_IMPORT;
    let mut w = W::new("task");
    w.clip("One");
    w.app.clip_import_tick(w.hl.ctx());
    let task = w.app.busy.info(&CLIP_IMPORT).expect("the import is a task of the registry");
    assert_eq!((task.label.as_str(), task.cancellable), ("Importing saved web pages…", false));
    assert!(w.app.busy.list().iter().any(|t| t.label == "Importing saved web pages…"), "it is listed in the indicator");
    assert!(w.app.busy.begin(CLIP_IMPORT, "a second one").is_none(), "a second start is refused");
    assert!(w.app.busy_jobs().contains(&"the import of saved web pages"));
    w.until_handled();
    assert!(!w.app.busy.is_running(&CLIP_IMPORT), "gone when the result is taken");
}

// spec: CLIP-067, CLIP-009
#[test]
fn clip_067_without_a_ping_the_spool_is_looked_at_at_start_and_every_few_seconds() {
    use std::time::{Duration, Instant};
    let mut look = super::clip_import::ClipImport::default();
    let t0 = Instant::now();
    let ms = Duration::from_millis;
    assert!(look.due(t0), "at start");
    assert!(!look.due(t0 + ms(100)) && !look.due(t0 + ms(2900)), "not between the looks: an idle window wakes no more often than before");
    assert!(look.due(t0 + ms(3000)), "the fallback when no ping came");
    look.look_now();
    assert!(look.due(t0 + ms(3100)), "a ping makes the next look due at once");
}

// spec: CLIP-067
#[test]
fn clip_067_a_ping_of_the_native_host_starts_the_import_at_once_not_at_the_next_look() {
    let mut w = W::new("ping");
    let dir = w._dir.join("instance");
    std::fs::create_dir_all(&dir).unwrap();
    w.app.handover = Some(crate::instance::listen(&dir).unwrap());
    // a look has just been made: the next one by time is far away, so only the ping can start the import
    w.hl.frames(&mut w.app, 2);
    w.app.clip_import.looked_just_now_and_the_next_is_far();
    let text = r#"{"version":1,"scope":"page","url":"https://e.org/x","title":"Pinged","html":"<p>hello</p>"}"#;
    receive(&w.spool, text.as_bytes()).unwrap();
    assert!(crate::instance::ping_clips(&dir), "the running Shale answers the ping");
    poll_until("the ping starts the import before any look by time", || {
        w.hl.frame(&mut w.app, vec![]);
        w.spooled_files() == 0
    });
}

// spec: CLIP-067
#[test]
fn clip_067_a_ping_that_cannot_be_delivered_is_false_and_quick_and_the_look_every_few_seconds_remains() {
    let dir = TestDir::new("clip-ping-none");
    // one try each, no retry (the look-up of the call is counted, DEV-130)
    let before = crate::instance::calls_made();
    assert!(!crate::instance::ping_clips(dir.path()), "no Shale runs: no socket");
    // the socket that a crash left behind has nobody behind it
    drop(crate::instance::listen(dir.path()).unwrap());
    assert!(!crate::instance::ping_clips(dir.path()));
    assert_eq!(crate::instance::calls_made() - before, 2, "the host tried once for each ping and did not wait for the Shale to come up");
}

// spec: CLIP-012, CLIP-009, CLIP-066
#[test]
fn clip_012_a_clip_for_the_open_vault_is_in_its_index_and_one_for_another_vault_is_only_a_file() {
    let mut w = W::new("targets");
    w.clip("Into the open vault");
    w.until_handled();
    let notes: Vec<_> = w.app.vault.as_ref().unwrap().notes.keys().filter(|p| p.starts_with("addons/Clips")).cloned().collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(w.a.join(&notes[0]).is_file());
    // the spool is empty after
    assert_eq!(std::fs::read_dir(&w.spool).unwrap().flatten().filter(|e| e.path().is_file()).count(), 0);
    // another vault is the target: the file is written there and the open vault is untouched
    let b = w.b.clone();
    w.app.cfg.clipper.change(b.clone(), "Web".into());
    w.app.save_config();
    w.clip("Into the other vault");
    w.until_handled();
    assert_eq!(std::fs::read_dir(b.join("addons/Web").join(format!("{:04}/{:02}", crate::addons::layout::current_month().0, crate::addons::layout::current_month().1))).unwrap().flatten().count(), 1);
    assert!(w.app.vault.as_ref().unwrap().notes.keys().all(|p| !p.starts_with("addons/Web")));
    // CLIP-066: nothing of the target or the spool is in either vault's own folder, only the one preference
    for vault in [&w.a, &w.b] {
        for entry in std::fs::read_dir(vault.join(".shale")).unwrap().flatten() {
            let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
            assert!(!text.contains("\"rev\"") && !text.contains("\"folder\"") && !text.contains("Web"), "{:?}: {text}", entry.path());
        }
        let settings: serde_json::Value = serde_json::from_slice(&std::fs::read(vault.join(".shale/settings.json")).unwrap()).unwrap();
        assert_eq!(settings["clipper"], serde_json::json!({"show_import_dialog": false}), "the one preference stays, nothing else of the clipper");
    }
}
