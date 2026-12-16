//! Settings → Web clipper → Browsers for the web clipper (CLIP-013, CLIP-014, EXT-237), driven through the whole window: a tick
//! installs the manifest of that browser in the home folder of the test, an untick removes it, and the status says
//! what is there.

use crate::app::{Options, SettingsTab, ShaleApp};
use crate::clip::manifest::{manifest_path, status, system_registry, Env, Status, BROWSERS};
use crate::ui_test_support::Headless;
use eframe::egui::PointerButton;

fn firefox() -> &'static crate::clip::manifest::Browser {
    &BROWSERS[0]
}

// spec: CLIP-013, CLIP-014, EXT-237
#[test]
fn clip_014_ticking_a_browser_installs_its_manifest_and_unticking_removes_it() {
    let dir = test_dir::TestDir::new("clip-browsers-ui");
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    let env = Env::current().unwrap();
    let path = manifest_path(&env, firefox());
    let _ = std::fs::remove_file(&path);
    let mut hl = Headless::new();
    hl.set_size(eframe::egui::Vec2::new(1500.0, 1800.0));
    hl.frames(&mut app, 4);
    app.open_settings(SettingsTab::Addon(super::clipper_page::key()));
    hl.frames(&mut app, 4);
    assert!(hl.text.iter().any(|(t, _)| t == "Firefox"), "{:?}", hl.text);
    assert_eq!(status(&env, &*system_registry(), firefox()), Status::NotInstalled);
    let click = |hl: &mut Headless, app: &mut ShaleApp, label: &str| {
        let r = hl.find_label(app, label);
        hl.click(app, r.left_center() + eframe::egui::vec2(8.0, 0.0), PointerButton::Primary);
        hl.frames(app, 4);
    };
    click(&mut hl, &mut app, "Firefox");
    assert!(path.is_file(), "the manifest is written to {}", path.display());
    assert_eq!(status(&env, &*system_registry(), firefox()), Status::Current);
    assert!(hl.text.iter().any(|(t, _)| t == "installed"), "the status says so: {:?}", hl.text);
    click(&mut hl, &mut app, "Firefox");
    assert!(!path.exists(), "unticking removes what Shale wrote");
}
