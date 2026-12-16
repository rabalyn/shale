//! EXT-154: the plan of a push keeps the trees of the notes between two plans. Counted (DEV-130), never timed.

use super::sink_marks::cached_make;
use crate::sinks::{choose, doc_cache::DocCache, plan::HashCache, settings::SinkSettings};
use crate::vault::Vault;
use crate::vault_state::VaultSettings;
use serde_json::json;
use shale_source_protocol::SinkDecl;
use test_dir::TestDir;

/// The plan of a sink that takes trees, for the notes of `vault`, through `cache`; the hashes of its note entries by key.
fn plan(vault: &Vault, cache: &DocCache, version: &str) -> Vec<(String, String)> {
    let decl: SinkDecl = serde_json::from_value(json!({"id": "push", "name": "Test", "push_label": "Push", "reads": ["notes"], "note_form": "blocks", "settings_schema": {"type": "object", "properties": {}}})).unwrap();
    let mut sink = SinkSettings { enabled: true, ..SinkSettings::default() };
    sink.rules.all_notes = true;
    let make = cached_make(cache, version.to_string());
    let built = choose::build_with(vault, &VaultSettings::default(), &sink, &decl, &|_: &str, _: &str| None, choose::Docs { make: Some(&make), render_version: version, overlay: None }, &mut HashCache::default()).unwrap();
    built.plan.page(0).entries.into_iter().map(|e| (e.key, e.sha256)).collect()
}

fn vault_of(dir: &TestDir) -> Vault {
    for n in 0..5 {
        std::fs::write(dir.join(format!("N{n}.md")), format!("# Note {n}\n\ntext of note {n}\n")).unwrap();
    }
    Vault::open(dir).unwrap()
}

// spec: EXT-154
#[test]
fn ext_154_a_second_plan_with_one_changed_note_builds_exactly_one_tree() {
    let dir = TestDir::new("sink-plan-cache");
    let vault = vault_of(&dir);
    let cache = DocCache::default();
    let first = plan(&vault, &cache, "v1");
    assert_eq!((first.len(), cache.builds()), (5, 5), "the first plan builds every tree");
    assert_eq!(plan(&vault, &cache, "v1"), first, "a plan from the cache has the same hashes");
    assert_eq!(cache.builds(), 5, "nothing changed: no tree is built");
    std::fs::write(dir.join("N2.md"), "# Note 2\n\nan edited note of another length\n").unwrap();
    let vault = Vault::open(&dir).unwrap();
    let third = plan(&vault, &cache, "v1");
    assert_eq!(cache.builds(), 6, "exactly the edited note");
    let changed: Vec<&str> = first.iter().zip(&third).filter(|(a, b)| a != b).map(|(a, _)| a.0.as_str()).collect();
    assert_eq!(changed, ["N2.md"]);
}

// spec: EXT-154, MERM-025
#[test]
fn ext_154_a_new_renderer_version_builds_every_tree_again() {
    let dir = TestDir::new("sink-plan-cache-version");
    let vault = vault_of(&dir);
    let cache = DocCache::default();
    plan(&vault, &cache, "v1");
    plan(&vault, &cache, "v2");
    assert_eq!(cache.builds(), 10);
}

/// The hash of `A.md` in the plan of a sink that sends notes and files, with the trees made by `make`.
fn hash_of_a(vault: &Vault, make: choose::MakeDoc) -> String {
    let decl: SinkDecl = serde_json::from_value(json!({"id": "push", "name": "Test", "push_label": "Push", "reads": ["notes", "files"], "note_form": "blocks", "settings_schema": {"type": "object", "properties": {}}})).unwrap();
    let mut sink = SinkSettings { enabled: true, ..SinkSettings::default() };
    sink.rules.all_notes = true;
    let built = choose::build_with(vault, &VaultSettings::default(), &sink, &decl, &|_: &str, _: &str| None, choose::Docs { make: Some(make), render_version: "", overlay: None }, &mut HashCache::default()).unwrap();
    built.plan.page(0).entries.into_iter().find(|e| e.key == "A.md").unwrap().sha256
}

// spec: ADDON-044, EXT-154
#[test]
fn addon_044_the_marks_make_the_tree_with_the_held_back_files_of_the_push_and_a_kept_tree_of_another_set_is_not_used() {
    let dir = TestDir::new("sink-plan-cache-held");
    std::fs::write(dir.join("A.md"), "# A\n\n![[evil.svg]]\n").unwrap();
    std::fs::write(dir.join("evil.svg"), "<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>").unwrap();
    let cache = DocCache::default();
    let make = cached_make(&cache, String::new());
    let before = hash_of_a(&Vault::open(&dir).unwrap(), &make);
    // an e-mail that is not sent links the file: it is held back now, the note itself is the same file as before
    std::fs::write(dir.join("Mail.md"), "---\ntype: email\n---\n[[evil.svg]]\n").unwrap();
    let vault = Vault::open(&dir).unwrap();
    let marks = hash_of_a(&vault, &make);
    let push = hash_of_a(&vault, &crate::sink_doc::make_json);
    // the break: leave `held` out of the words `fingerprint` hashes in `cached_make`: the kept tree of the first plan is used again
    assert_eq!(marks, push, "the marks and the push hash the same tree");
    assert_ne!(marks, before, "a tree made for another set of files is not used");
}
