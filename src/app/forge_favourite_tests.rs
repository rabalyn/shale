//! Setting a favourite (FRG-294, #1568), with a settings file of the test's own.

use super::*;
use crate::app::{Options, ShaleApp};
use crate::config::testing::TestConfig;
use crate::config::Config;
use serde_json::json;
use std::path::PathBuf;

/// A window whose settings are saved to a file of this test, with one forge account.
struct W {
    app: ShaleApp,
    _dir: test_dir::TestDir,
    t: TestConfig,
}

impl W {
    fn new(tag: &str, repos: Value) -> W {
        let t = TestConfig::new(tag);
        let dir = test_dir::TestDir::new(&format!("forge-favourite-{tag}"));
        crate::userguide::write_demo_vault(&dir).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.persist_config = true;
        app.cfg.addons.insert(ADDON.into(), json!({"accounts": [{"id": "a1", "name": "Home", "url": "https://forge.example.test", "kind": "forgejo", "repos": repos}]}));
        app.save_config();
        app.settings_file_baseline();
        app.forge.sync_accounts(&crate::app::forge::forge_accounts(&app.cfg.addons));
        W { app, _dir: dir, t }
    }

    fn file(&self) -> PathBuf {
        self.t.file()
    }

    fn favourites(&self) -> Vec<String> {
        self.app.forge.account("a1").unwrap().entry.repos.clone()
    }

    fn in_file(&self) -> Vec<String> {
        crate::app::forge::forge_accounts(&Config::load().0.addons).into_iter().flat_map(|a| a.repos).collect()
    }

    fn told(&self) -> bool {
        self.app.toasts.iter().any(|(m, _)| m.contains("was not changed"))
    }
}

// spec: FRG-294
#[test]
fn frg_294_two_toggles_one_after_the_other_are_both_in_the_file_and_in_the_window_at_once() {
    let mut w = W::new("two", json!([{"name": "o/a", "note": "kept"}]));
    assert!(w.app.set_forge_favourite("a1", "o/b", true));
    assert!(w.app.set_forge_favourite("a1", "o/c", true));
    assert_eq!(w.favourites(), ["o/a", "o/b", "o/c"]);
    assert_eq!(w.in_file(), ["o/a", "o/b", "o/c"]);
    assert!(std::fs::read_to_string(w.file()).unwrap().contains("note = \"kept\""), "a row keeps what else it holds");
    assert!(w.app.set_forge_favourite("a1", "O/A", false), "names are compared without case");
    assert_eq!(w.in_file(), ["o/b", "o/c"]);
    assert!(!w.told());
}

// spec: FRG-294, CFG-095
#[test]
fn frg_294_a_change_another_program_made_to_the_file_is_taken_in_and_not_overwritten() {
    let mut w = W::new("outside", json!([]));
    let text = std::fs::read_to_string(w.file()).unwrap().replace("name = \"Home\"", "name = \"Renamed\"");
    crate::config::write_private(&w.file(), text.as_bytes()).unwrap();
    assert!(w.app.set_forge_favourite("a1", "o/a", true));
    assert_eq!(w.app.forge.account("a1").unwrap().entry.name, "Renamed");
    let after = std::fs::read_to_string(w.file()).unwrap();
    assert!(after.contains("name = \"Renamed\"") && after.contains("o/a"), "{after}");
}

// spec: FRG-294
#[test]
fn frg_294_a_save_that_fails_leaves_the_favourite_as_it_was_and_says_so() {
    let mut w = W::new("fails", json!([{"name": "o/a"}]));
    // a folder in the place of the file: it can be neither read nor replaced
    std::fs::remove_file(w.file()).unwrap();
    std::fs::create_dir_all(w.file().join("in-the-way")).unwrap();
    assert!(!w.app.set_forge_favourite("a1", "o/b", true));
    assert!(!w.app.set_forge_favourite("a1", "o/a", false));
    assert_eq!(w.favourites(), ["o/a"]);
    assert_eq!(crate::app::forge::forge_accounts(&w.app.cfg.addons)[0].repos, ["o/a"], "the settings in memory too: a later save must not bring the change back");
    assert!(w.told(), "{:?}", w.app.toasts.iter().map(|(m, _)| m).collect::<Vec<_>>());
}

// spec: FRG-294
#[test]
fn frg_294_the_value_keeps_the_form_it_was_in() {
    assert_eq!(with_favourite(None, "o/a", true), Some(json!([{"name": "o/a"}])));
    assert_eq!(with_favourite(Some(&json!("o/a, o/b")), "o/c", true), Some(json!("o/a, o/b, o/c")));
    assert_eq!(with_favourite(Some(&json!("o/a\no/b")), "o/a", false), Some(json!("o/b")));
    assert_eq!(with_favourite(Some(&json!(["o/a"])), "o/b", true), Some(json!(["o/a", "o/b"])));
    assert_eq!(with_favourite(Some(&json!([{"name": "o/a"}])), "O/a", true), None, "it is one already");
    assert_eq!(with_favourite(Some(&json!([])), "o/a", false), None);
}
