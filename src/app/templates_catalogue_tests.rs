//! The window gives the template catalogue the packages of the add-ons that are on (EXT-272, #1239): the catalogue knows no add-on and reads the folders of the list it is given, which
//! the window makes with the installer (`app/templates.rs`). A window of a test has no add-on rig, so its list is the package of this repository (the sets of the LaTeX add-on's crate),
//! unless a test gives another.

use super::templates::test_packages;
use super::{Options, ShaleApp};
use crate::config::testing::TestConfig;
use crate::pdf::tex::catalogue;
use crate::ui_test_support::Headless;
use test_dir::TestDir;

// spec: EXT-272
#[test]
fn ext_272_the_window_gives_the_catalogue_the_list_of_packages_and_an_empty_list_leaves_it_empty_and_not_available() {
    let _cfg = TestConfig::new("catalogue-window");
    let dir = TestDir::new("catalogue-window");
    std::fs::write(dir.join("Welcome.md"), "# Welcome\n").unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    let mut hl = Headless::new();
    // the list of a test window is the package of this repository, with its path built as the code builds it
    let repository = test_packages::repository();
    assert_eq!(repository.dir, Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("crates").join("shale-addon-latex").join("sets")));
    app.publish_addon_templates();
    assert!(catalogue::available() && catalogue::entries().len() >= 11, "the sets of the add-on's package are offered");
    // a window whose add-ons offer no catalogue: the list is empty, and what was offered goes (the list is made again when the add-ons that are on change)
    test_packages::set(Some(Vec::new()));
    app.cfg.enabled_addons = vec!["somethingelse".to_string()];
    app.publish_addon_templates();
    assert!(catalogue::entries().is_empty() && !catalogue::available(), "no package, no catalogue");
    // and back
    test_packages::set(None);
    app.cfg.enabled_addons = Vec::new();
    app.publish_addon_templates();
    assert!(catalogue::available() && !catalogue::entries().is_empty());
    // the window's jobs end before its folder goes (DEV-055)
    hl.settle(&mut app);
}
