//! The sinks of the add-ons are read from what the window keeps, not from the add-on files, in every frame (EXT-155, #1200). The installer of the
//! test counts what the app asks of it, so the tests count work and never time (DEV-130).

use crate::app::{Options, ShaleApp};
use crate::extension::app::testkit::{counted, paper_sink};
use crate::extension::package::installer::{Installer, Kind, Request, Shipped};
use crate::extension::package::store::{Installed, Outcome, Staged};
use crate::sinks::settings::{self, SinkSettings};
use crate::ui_test_support::Headless;
use shale_source_protocol::Manifest;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;

#[derive(Default)]
struct Counts {
    installed: AtomicUsize,
    manifest: AtomicUsize,
}

impl Counts {
    fn now(&self) -> (usize, usize) {
        (self.installed.load(SeqCst), self.manifest.load(SeqCst))
    }
}

/// The installer that counts the reads of the list and of the manifests.
struct Counting {
    inner: Box<dyn Installer>,
    counts: Arc<Counts>,
}

impl Installer for Counting {
    fn kind(&self) -> Kind {
        self.inner.kind()
    }
    fn install(&self, request: &Request) -> Result<Outcome, String> {
        self.inner.install(request)
    }
    fn confirm(&self, staged: Staged) -> Result<Installed, String> {
        self.inner.confirm(staged)
    }
    fn cancel(&self, staged: Staged) {
        self.inner.cancel(staged);
    }
    fn installed(&self) -> Vec<Shipped> {
        self.counts.installed.fetch_add(1, SeqCst);
        self.inner.installed()
    }
    fn helper(&self, id: &str) -> Option<PathBuf> {
        self.inner.helper(id)
    }
    fn ships(&self, id: &str) -> bool {
        self.inner.ships(id)
    }
    fn manifest(&self, id: &str) -> Option<Manifest> {
        self.counts.manifest.fetch_add(1, SeqCst);
        self.inner.manifest(id)
    }
}

// spec: EXT-155
#[test]
fn ext_155_many_frames_read_no_add_on_file_and_a_switch_or_a_change_of_the_installed_set_rebuilds_once() {
    let dir = test_dir::TestDir::new("sink-cache");
    std::fs::write(dir.join("A.md"), "# A\n").unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    let counts = Arc::new(Counts::default());
    let c = Arc::clone(&counts);
    let fixture = counted("sink-cache", &paper_sink(), move |inner| Box::new(Counting { inner, counts: c }));
    app.addons_app = fixture.app;
    app.cfg.enabled_addons.push("paper".to_string());
    settings::write(&mut app.vdata.settings, "paper", "push", &SinkSettings { enabled: true, ..SinkSettings::default() });
    let mut hl = Headless::new();
    hl.frames(&mut app, 3);
    let after_start = counts.now();
    assert!(after_start.0 >= 1 && after_start.1 >= 1, "the list and the manifests were read when the app started: {after_start:?}");
    assert_eq!(app.addons_app.sink_list(&app.cfg.enabled_addons).len(), 1, "the sink is listed");

    // many frames: nothing is read again
    hl.frames(&mut app, 40);
    assert_eq!(counts.now(), after_start, "40 frames read neither the list nor a manifest");

    // switching the add-on off and on is a filter of what is kept: nothing is read
    app.cfg.enabled_addons.clear();
    hl.frames(&mut app, 3);
    assert!(app.addons_app.sink_list(&app.cfg.enabled_addons).is_empty(), "switched off: no sink");
    app.cfg.enabled_addons.push("paper".to_string());
    hl.frames(&mut app, 3);
    assert_eq!(app.addons_app.sink_list(&app.cfg.enabled_addons).len(), 1, "switched on: the sink is back");
    assert_eq!(counts.now(), after_start, "off and on read no file");

    // a change of the installed set (the install path drops what is kept) reads the list once and each manifest once, then nothing
    app.addons_app.installer_changed();
    hl.frames(&mut app, 20);
    let after_change = counts.now();
    assert_eq!(after_change.0 - after_start.0, 1, "the list is read once after the change");
    // each installed add-on's manifest once, and the forge add-on's once more: the window asks for it by its id for the records of the forge accounts (FRG-114), installed or not, and `Cached` keeps the answer (EXT-155)
    assert_eq!(after_change.1 - after_start.1, app.addons_app.installed().len() + 1, "each manifest, and the forge manifest, is read once after the change");
    hl.frames(&mut app, 20);
    assert_eq!(counts.now(), after_change, "and nothing more in the frames after it");
}

// spec: LINK-067
#[test]
fn link_067_the_note_types_of_the_add_ons_are_read_from_what_is_kept_and_only_a_change_of_the_installed_set_or_of_the_add_ons_that_are_on_reads_them_again() {
    let dir = test_dir::TestDir::new("types-cache");
    std::fs::write(dir.join("A.md"), "---\ntype: recipe\n---\n# A\n").unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    let counts = Arc::new(Counts::default());
    let c = Arc::clone(&counts);
    let fixture = counted("types-cache", &paper_sink(), move |inner| Box::new(Counting { inner, counts: c }));
    app.addons_app = fixture.app;
    app.cfg.enabled_addons.push("paper".to_string());
    let mut hl = Headless::new();
    app.open_settings(crate::app::SettingsTab::Graph);
    hl.frames(&mut app, 4);
    let (after_start, builds) = (counts.now(), crate::settings::graph::REGISTRY_BUILDS.with(std::cell::Cell::get));

    // the type of a note changes three times: three registries, and no add-on file is read for them
    for kind in ["trip", "idea", "plan"] {
        app.vault.as_mut().unwrap().set_note_text(std::path::Path::new("A.md"), &format!("---\ntype: {kind}\n---\n# A\n"));
        hl.frames(&mut app, 4);
    }
    assert_eq!(crate::settings::graph::REGISTRY_BUILDS.with(std::cell::Cell::get), builds + 3, "one registry for each change of a value");
    assert_eq!(counts.now(), after_start, "the manifests are not read for a registry");

    // an add-on switched off and on: one registry for each, still no file
    app.cfg.enabled_addons.clear();
    hl.frames(&mut app, 4);
    app.cfg.enabled_addons.push("paper".to_string());
    hl.frames(&mut app, 4);
    assert_eq!(crate::settings::graph::REGISTRY_BUILDS.with(std::cell::Cell::get), builds + 5);
    assert_eq!(counts.now(), after_start, "a switch reads no add-on file");

    // a change of the installed set: one registry, and each manifest is read once
    app.addons_app.installer_changed();
    hl.frames(&mut app, 10);
    assert_eq!(crate::settings::graph::REGISTRY_BUILDS.with(std::cell::Cell::get), builds + 6, "one registry for the change of the installed set");
    let after_change = counts.now();
    assert_eq!(after_change.1 - after_start.1, app.addons_app.installed().len() + 1, "each manifest, and the forge manifest (FRG-114), is read once");
    hl.frames(&mut app, 10);
    assert_eq!(counts.now(), after_change, "and nothing in the frames after it");
}
