//! EXT-234, EXT-243: the settings search finds the labels of an importer's form on its add-on's page, from the importer's declaration alone.

use super::addon_page;
use super::addon_tabs::section_anchor;
use crate::extension::app::testkit::{linux, quick, VERSION};
use crate::extension::app::{AddonsApp, Env};
use crate::extension::package::installer::{installer, Kind};
use crate::extension::package::store::Store;
use crate::importers::testkit::{FakeLaunchers, MANIFEST};
use std::sync::Arc;
use test_dir::TestDir;

// spec: EXT-243, EXT-234
#[test]
fn ext_243_the_search_finds_the_labels_of_the_importers_form_and_names_its_section() {
    let dir = TestDir::new("importer-search");
    let (data, shipped) = (dir.join("data"), dir.join("shipped"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&shipped).unwrap();
    std::fs::write(shipped.join(linux().helper_name("wiki")), b"#!/bin/sh\n").unwrap();
    std::fs::write(shipped.join("shale-source-wiki.toml"), MANIFEST).unwrap();
    let app = AddonsApp::new(Env {
        installer: installer(Kind::InApp, Store::new(data.clone()), linux(), VERSION, shipped),
        launchers: Box::new(FakeLaunchers { script: Arc::default(), made: Arc::default() }),
        allow_experimental: true,
        timing: quick(),
        data_root: data,
        index_save_every: std::time::Duration::ZERO,
    });
    let extras = addon_page::extras(&app, &[]);
    let anchor = section_anchor("wiki", "importer.import");
    for want in ["Read from", "Into a new folder", "Import a wiki…"] {
        let row = extras.iter().find(|e| e.label.ends_with(want)).unwrap_or_else(|| panic!("the search finds {want:?}: {:?}", extras.iter().map(|e| &e.label).collect::<Vec<_>>()));
        assert_eq!(row.id, anchor, "{want:?} is anchored on the importer's section");
    }
}
