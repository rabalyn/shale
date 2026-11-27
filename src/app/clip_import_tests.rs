//! The window's side of the import of saved web pages: a request of the browser to change the clip target is
//! applied by Shale, the one writer of the settings (CLIP-062, CLIP-063).

use super::{Options, ShaleApp};
use crate::clip::{receive, vault_id};
use crate::config::testing::TestConfig;
use crate::ui_test_support::{poll_until, Headless};
use std::path::Path;
use test_dir::TestDir;

struct W {
    app: ShaleApp,
    hl: Headless,
    spool: std::path::PathBuf,
    a: std::path::PathBuf,
    b: std::path::PathBuf,
    _dir: TestDir,
    _config: TestConfig,
}

impl W {
    /// A window that knows two vaults and has its own spool and settings file.
    fn new(tag: &str) -> W {
        let config = TestConfig::new(tag);
        let dir = TestDir::new(&format!("clip-window-{tag}"));
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::create_dir(&a).unwrap();
        std::fs::create_dir(&b).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(a.clone()), view: None, keys: None }, false);
        app.persist_config = true;
        app.cfg.vaults.add(&b);
        app.cfg.vaults.add(&a);
        let spool = dir.join("spool");
        app.clip_import.spool = Some(spool.clone());
        let (a, b) = (crate::known_vaults::canonical(&a), crate::known_vaults::canonical(&b));
        let mut w = W { app, hl: Headless::new(), spool, a, b, _dir: dir, _config: config };
        w.hl.settle(&mut w.app);
        w
    }

    fn ask(&mut self, vault: &Path, folder: &str, rev: u64) {
        let text = format!(r#"{{"version":1,"type":"set_target","vault":"{}","folder":"{folder}","rev":{rev}}}"#, vault_id(vault));
        receive(&self.spool, text.as_bytes()).unwrap();
        self.app.clip_import.look_now();
    }

    /// Frames until the spool holds no request and the import is done.
    fn until_handled(&mut self) {
        poll_until("the request is handled", || {
            self.hl.frame(&mut self.app, vec![]);
            !self.app.clip_import.running() && std::fs::read_dir(&self.spool).map_or(true, |d| d.flatten().all(|e| e.path().is_dir()))
        });
    }

    fn said(&self, part: &str) -> bool {
        self.app.toasts.iter().any(|(t, _)| t.contains(part))
    }
}

// spec: CLIP-062, CLIP-058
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
