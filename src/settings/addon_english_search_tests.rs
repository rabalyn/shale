//! LANG-028: with the window in another language, the settings search finds the texts of an add-on in English too and shows
//! them in the chosen language.

use super::registry::{self, Extra};
use super::{addon_fields, addon_page, sink_fields};
use crate::extension::app::testkit::{linux, quick, VERSION};
use crate::extension::app::{AddonsApp, Env};
use crate::extension::package::installer::{installer, Installer, Kind, Request, Shipped};
use crate::extension::package::store::{Installed, Outcome, Staged, Store};
use crate::i18n;
use crate::importers::testkit::FakeLaunchers;
use crate::keys::Keymap;
use crate::vault_state::VaultSettings;
use shale_source_protocol::Manifest;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use test_dir::TestDir;

const EN: &str = "addon-name = Shopping\nlists-name = Shopping lists\npictures-title = Show pictures\npictures-help = Whether pictures are shown.\nhousehold = Household\nsink-name = Flyer\nsink-push = Send\naddress = Target address\nlinks-name = Photo box\nlinks-insert = Snapshot\n";
const DE: &str = "addon-name = Einkaufen\nlists-name = Einkaufszettel\npictures-title = Bilder zeigen\npictures-help = Ob Bilder gezeigt werden.\nhousehold = Haushalt\nsink-name = Faltblatt\nsink-push = Senden\naddress = Zieladresse\nlinks-name = Bilderkiste\nlinks-insert = Schnappschuss\n";

/// A made-up add-on whose labels are keys.
const KEYED: &str = r#"
languages = ["en", "de"]
name = { key = "addon-name" }
version = "1.0.0"
link_assist = "zqe"
[protocol]
min = "1.0"
max = "1.0"
[shared_lists]
name = { key = "lists-name" }
icon = "tasks"
[link_source]
name = { key = "links-name" }
icon = "tasks"
[link_source.insert]
label = { key = "links-insert" }
icon = "tasks"
[settings_schema]
type = "object"
description = "Settings of the add-on."
[settings_schema.properties.pictures]
type = "boolean"
title = { key = "pictures-title" }
description = { key = "pictures-help" }
default = true
[account_schema]
[[account_schema.fields]]
id = "household"
label = { key = "household" }
kind = "text"
[[sinks]]
id = "push"
name = { key = "sink-name" }
push_label = { key = "sink-push" }
[sinks.settings_schema]
type = "object"
[sinks.settings_schema.properties.address]
type = "string"
title = { key = "address" }
"#;

/// The same kind of add-on without texts of its own.
const PLAIN: &str = r#"
name = "Pinboard"
version = "1.0.0"
[protocol]
min = "1.0"
max = "1.0"
[settings_schema]
type = "object"
description = "Settings of the add-on."
[settings_schema.properties.colours]
type = "boolean"
title = "Show colours"
description = "Whether colours are shown."
default = true
"#;

/// How often a manifest was read, as shown and in English.
#[derive(Default)]
pub(crate) struct Reads {
    shown: Cell<usize>,
    english: Cell<usize>,
}

struct Counting {
    inner: Box<dyn Installer>,
    reads: Rc<Reads>,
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
        self.inner.installed()
    }
    fn helper(&self, id: &str) -> Option<PathBuf> {
        self.inner.helper(id)
    }
    fn ships(&self, id: &str) -> bool {
        self.inner.ships(id)
    }
    fn manifest(&self, id: &str) -> Option<Manifest> {
        self.reads.shown.set(self.reads.shown.get() + 1);
        self.inner.manifest(id)
    }
    fn english_manifest(&self, id: &str) -> Option<Manifest> {
        self.reads.english.set(self.reads.english.get() + 1);
        self.inner.english_manifest(id)
    }
}

/// The add-on state with the keyed add-on under `id` and the one without languages as `plain`, shipped in `dir`.
pub(crate) fn keyed_app(dir: &TestDir, id: &str) -> (AddonsApp, Rc<Reads>) {
    let (data, shipped) = (dir.join("data"), dir.join("shipped"));
    let languages = shipped.join(format!("shale-source-{id}.i18n"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&languages).unwrap();
    std::fs::write(languages.join("en.ftl"), EN).unwrap();
    std::fs::write(languages.join("de.ftl"), DE).unwrap();
    for (id, manifest) in [(id, KEYED), ("plain", PLAIN)] {
        std::fs::write(shipped.join(linux().helper_name(id)), b"#!/bin/sh\n").unwrap();
        std::fs::write(shipped.join(format!("shale-source-{id}.toml")), format!("id = \"{id}\"\n{manifest}")).unwrap();
    }
    let reads = Rc::new(Reads::default());
    let inner: Box<dyn Installer> = installer(Kind::InApp, Store::new(data.clone()), linux(), VERSION, shipped);
    let app = AddonsApp::new(Env {
        installer: Box::new(Counting { inner, reads: Rc::clone(&reads) }),
        launchers: Box::new(FakeLaunchers { script: Arc::default(), made: Arc::default() }),
        allow_experimental: true,
        timing: quick(),
        data_root: data,
        index_save_every: std::time::Duration::ZERO,
    });
    (app, reads)
}

fn rows(app: &AddonsApp) -> Vec<Extra> {
    let mut rows = addon_fields::extras(app, &serde_json::Map::new());
    rows.extend(sink_fields::extras(app, &VaultSettings::default()));
    rows.extend(addon_page::extras(app, &[]));
    rows
}

/// The labels of the hits for `query` with the anchor `id`.
fn found(rows: &[Extra], query: &str, id: &str) -> Vec<String> {
    let keymap = Keymap::from_overrides_for(&Default::default(), false);
    registry::search(query, &keymap, rows).into_iter().filter(|h| h.id == id).map(|h| h.label).collect()
}

const CASES: [(&str, &str, &str, &str); 5] = [
    ("show pictures", "bilder zeigen", "addons.demo.pictures", "Einkaufen: Bilder zeigen"),
    ("household", "haushalt", "addon-accounts.demo", "Einkaufen: Haushalt"),
    ("shopping", "einkaufen", "addon-page.demo.status", "Einkaufen"),
    ("flyer", "faltblatt", "sinks.demo.push", "Faltblatt"),
    ("target address", "zieladresse", "sinks.demo.push.address", "Faltblatt: Zieladresse"),
];

// spec: LANG-028
#[test]
fn lang_028_the_search_finds_an_add_ons_labels_in_german_and_english_and_shows_german() {
    i18n::select("de");
    let dir = TestDir::new("english-search-de");
    let (app, _) = keyed_app(&dir, "demo");
    let rows = rows(&app);
    for (english, german, id, shown) in CASES {
        assert_eq!(found(&rows, english, id), [shown], "{english}");
        assert_eq!(found(&rows, german, id), [shown], "{german}");
    }
    i18n::select("en");
}

// spec: LANG-028
#[test]
fn lang_028_an_english_window_and_an_add_on_without_languages_have_no_extra_words() {
    i18n::select("en");
    let dir = TestDir::new("english-search-en");
    let (app, _) = keyed_app(&dir, "demo");
    let english = rows(&app);
    assert!(english.iter().all(|r| r.also.is_empty()), "{english:?}");
    assert_eq!(found(&english, "show pictures", "addons.demo.pictures"), ["Shopping: Show pictures"]);
    i18n::select("de");
    let dir = TestDir::new("english-search-plain");
    let (app, _) = keyed_app(&dir, "demo");
    let german = rows(&app);
    assert!(german.iter().filter(|r| r.id.contains("plain")).all(|r| r.also.is_empty()), "{german:?}");
    assert_eq!(found(&german, "show colours", "addons.plain.colours"), ["Pinboard: Show colours"]);
    i18n::select("en");
}

// spec: LANG-028
#[test]
fn lang_028_the_english_manifest_is_read_once_for_several_searches() {
    i18n::select("de");
    let dir = TestDir::new("english-search-reads");
    let (app, reads) = keyed_app(&dir, "demo");
    rows(&app);
    let shown = reads.shown.get();
    assert_eq!(reads.english.get(), 1, "only the add-on with texts of its own has an English manifest");
    for _ in 0..3 {
        rows(&app);
    }
    assert_eq!((reads.shown.get(), reads.english.get()), (shown, 1));
    i18n::select("en");
}
