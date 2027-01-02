//! EXT-134: the plan of a push from the vault: the choice by the publishing rules, files only when a chosen note shows them, the diagrams the
//! host draws, the hashes kept by size and time.

use super::choose::{build, build_with, fences, Built, DocInputs, Docs};
use super::plan::HashCache;
use super::settings::SinkSettings;
use crate::extension::texts::{check_manifest, Package};
use crate::vault::Vault;
use crate::vault_state::{PublishSettings, VaultSettings};
use serde_json::json;
use shale_source_protocol::{EntryKind, SinkDecl};
use std::cell::Cell;
use test_dir::TestDir;

pub(super) fn decl(extra: serde_json::Value) -> SinkDecl {
    let mut v = json!({"id": "push", "name": "Test", "push_label": "Push", "reads": ["notes", "files"], "settings_schema": {"type": "object", "properties": {}}});
    v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    serde_json::from_value(v).unwrap()
}

pub(super) fn rules(f: impl FnOnce(&mut PublishSettings)) -> SinkSettings {
    let mut s = SinkSettings { enabled: true, ..SinkSettings::default() };
    f(&mut s.rules);
    s
}

pub(super) fn no_render(_: &str, _: &str) -> Option<(&'static str, Vec<u8>)> {
    None
}

pub(super) fn keys(b: &Built) -> Vec<(String, EntryKind)> {
    b.plan.page(0).entries.iter().map(|e| (e.key.clone(), e.kind.clone())).collect()
}

pub(super) fn vault_of(dir: &TestDir, files: &[(&str, &str)]) -> Vault {
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    Vault::open(dir).unwrap()
}

// spec: EXT-134, XWIKI-001
#[test]
fn ext_134_the_privacy_rules_of_the_site_hold_for_an_unchosen_note_and_a_hidden_folder() {
    let dir = TestDir::new("sinks-choose-privacy");
    let vault = vault_of(&dir, &[("A.md", "# A\n\n![[pic.png]]\n[[Private/B]]\n"), ("Private/B.md", "# B\n"), (".hidden/H.md", "# H\n"), ("pic.png", "png"), ("Unused.png", "png2"), ("Private/secret.png", "s")]);
    let sink = rules(|r| {
        r.all_notes = true;
        r.exclude_folders = vec!["Private".into()];
    });
    let built = build(&vault, &VaultSettings::default(), &sink, &decl(json!({})), &no_render, &mut HashCache::default()).unwrap();
    assert_eq!(keys(&built), [("A.md".to_string(), EntryKind::Note), ("pic.png".to_string(), EntryKind::File)], "only the chosen note and the file it shows; nothing of Private, nothing hidden, no file nobody shows");
    assert_eq!(built.chosen, 1);
    // the hash of each entry is the hash of the file as it is on disk
    let entries = built.plan.page(0).entries;
    assert_eq!(entries[0].sha256, crate::digest::sha256_hex(&std::fs::read(dir.join("A.md")).unwrap()));
    assert_eq!(entries[1].size, 3);
}

// spec: EXT-134, XWIKI-001
#[test]
fn ext_134_the_note_property_of_the_sink_wins_over_the_rules() {
    let dir = TestDir::new("sinks-choose-property");
    let vault = vault_of(&dir, &[("Private/Yes.md", "---\nxwiki: true\n---\n# Yes\n"), ("Open/No.md", "---\nxwiki: false\n---\n# No\n"), ("Open/Plain.md", "# Plain\n")]);
    let sink = rules(|r| {
        r.include_folders = vec!["Open".into()];
        r.exclude_folders = vec!["Private".into()];
    });
    let with_property = build(&vault, &VaultSettings::default(), &sink, &decl(json!({"note_property": "xwiki"})), &no_render, &mut HashCache::default()).unwrap();
    let names: Vec<String> = keys(&with_property).into_iter().map(|(k, _)| k).collect();
    assert_eq!(names, ["Open/Plain.md", "Private/Yes.md"]);
    // a sink that names no property is not moved by one
    let without = build(&vault, &VaultSettings::default(), &sink, &decl(json!({})), &no_render, &mut HashCache::default()).unwrap();
    assert!(!keys(&without).iter().any(|(k, _)| k.starts_with("Private")));
}

// spec: EXT-134
#[test]
fn ext_134_a_formula_a_drawing_and_a_mermaid_block_are_render_entries_made_by_the_host_and_a_block_that_cannot_be_drawn_has_none() {
    let dir = TestDir::new("sinks-choose-render");
    let text = "# D\n\n```mermaid\ngraph TD; A-->B\n```\n\n```rust\nfn main() {}\n```\n\n```mermaid\nbroken\n```\n";
    let vault = vault_of(&dir, &[("D.md", text)]);
    let asked = Cell::new(0);
    let render = |language: &str, source: &str| {
        asked.set(asked.get() + 1);
        assert_eq!(language, "mermaid", "only the languages the host draws are asked");
        (source != "broken").then(|| ("png", b"\x89PNG-bytes".to_vec()))
    };
    let built = build(&vault, &VaultSettings::default(), &rules(|r| r.all_notes = true), &decl(json!({})), &render, &mut HashCache::default()).unwrap();
    assert_eq!(asked.get(), 2, "the two diagrams were asked for, the code block was not");
    let entries = built.plan.page(0).entries;
    assert_eq!(entries.len(), 2, "the note and one picture");
    let pic = &entries[1];
    assert_eq!((pic.kind.clone(), pic.key.as_str(), pic.block, pic.format.as_deref()), (EntryKind::Render, "D.md", Some(1), Some("png")));
    assert_eq!(pic.source_sha256.as_deref(), Some(crate::digest::sha256_hex(b"graph TD; A-->B").as_str()));
    assert_eq!((pic.size, pic.sha256.as_str()), (10, crate::digest::sha256_hex(b"\x89PNG-bytes").as_str()));
    assert!(built.warnings.iter().any(|w| w.contains("block 2 cannot be drawn")), "{:?}", built.warnings);
    shale_source_protocol::validate::Validate::validate(pic).unwrap();
}

// spec: EXT-134
#[test]
fn ext_134_a_file_that_carries_script_is_left_out_and_said_and_a_note_over_the_limit_is_reported() {
    let dir = TestDir::new("sinks-choose-active");
    let vault = vault_of(&dir, &[("A.md", "![[evil.svg]]\n![[ok.png]]\n"), ("evil.svg", "<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>"), ("ok.png", "png"), ("Long.md", "a long note, longer than the others\n")]);
    let sink = rules(|r| r.all_notes = true);
    let built = build(&vault, &VaultSettings::default(), &sink, &decl(json!({})), &no_render, &mut HashCache::default()).unwrap();
    let names: Vec<String> = keys(&built).into_iter().map(|(k, _)| k).collect();
    assert_eq!(names, ["A.md", "ok.png", "Long.md"]);
    assert!(built.warnings.iter().any(|w| w.starts_with("evil.svg is not sent")), "{:?}", built.warnings);
    let tight = build(&vault, &VaultSettings::default(), &sink, &decl(json!({"limits": {"note_bytes": 30}})), &no_render, &mut HashCache::default()).unwrap();
    assert_eq!(tight.plan.left_out.len(), 1, "Long.md is over a limit of 30 bytes, A.md is not");
    assert_eq!(tight.plan.left_out[0].key, "Long.md");
}

// spec: EXT-134
#[test]
fn ext_134_the_hash_of_an_unchanged_file_is_not_read_again() {
    let dir = TestDir::new("sinks-choose-cache");
    let vault = vault_of(&dir, &[("A.md", "![[p.png]]\n"), ("B.md", "b\n"), ("p.png", "png")]);
    let sink = rules(|r| r.all_notes = true);
    let mut cache = HashCache::default();
    build(&vault, &VaultSettings::default(), &sink, &decl(json!({})), &no_render, &mut cache).unwrap();
    assert_eq!(cache.hashed, 1, "the picture is read through the cache; the notes are sent from memory (EXT-159)");
    build(&vault, &VaultSettings::default(), &sink, &decl(json!({})), &no_render, &mut cache).unwrap();
    assert_eq!(cache.hashed, 1, "the second plan read nothing");
}

// spec: EXT-133
#[test]
fn ext_133_choose_all_asks_once_per_vault_and_takes_every_note_with_the_private_kinds() {
    let dir = TestDir::new("sinks-choose-all");
    let vault = vault_of(&dir, &[("A.md", "a\n"), ("Mail.md", "---\ntype: email\n---\nmail\n")]);
    let all = decl(json!({"choose": "all"}));
    let why = build(&vault, &VaultSettings::default(), &SinkSettings { enabled: true, ..SinkSettings::default() }, &all, &no_render, &mut HashCache::default()).unwrap_err();
    assert!(why.contains("every note of the vault"), "{why}");
    let ok = build(&vault, &VaultSettings::default(), &SinkSettings { enabled: true, all_confirmed: true, ..SinkSettings::default() }, &all, &no_render, &mut HashCache::default()).unwrap();
    assert_eq!(keys(&ok).len(), 2);
}

// spec: EXT-134
#[test]
fn ext_134_fenced_blocks_are_read_with_their_language_and_source() {
    let text = "intro\n\n```mermaid\nA-->B\n```\n\n~~~python\nprint(1)\n~~~\n\n````md\n```inner\n```\n````\n\n```js\nunclosed\n";
    let f = fences(text);
    assert_eq!(f.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(), ["mermaid", "python", "md", "js"]);
    assert_eq!(f[0].1, "A-->B");
    assert_eq!(f[2].1, "```inner\n```", "a longer fence holds a shorter one");
    assert_eq!(f[3].1, "unclosed", "a block that never closes ends with the note");
    assert!(fences("no code here\n    indented\n").is_empty());
}

// spec: EXT-149
#[test]
fn ext_149_a_sink_with_blocks_gets_the_json_of_the_tree_as_the_copy_and_its_hash_is_of_that_json() {
    use super::choose::{build_with, DocInputs};
    let dir = TestDir::new("sinks-choose-blocks");
    let vault = vault_of(&dir, &[("A.md", "# A\n\n![[pic.png]]\n[[B]]\n"), ("B.md", "b\n"), ("pic.png", "png")]);
    let sink = rules(|r| r.all_notes = true);
    let seen = std::cell::RefCell::new(Vec::new());
    let make = |_: &Vault, rel: &std::path::Path, text: &str, inputs: &DocInputs| {
        let mut notes: Vec<&String> = inputs.notes.iter().collect();
        notes.sort();
        seen.borrow_mut().push((rel.to_path_buf(), notes.into_iter().cloned().collect::<Vec<_>>(), inputs.files.iter().cloned().collect::<Vec<_>>(), inputs.page_keys.to_vec()));
        (format!("{{\"text\": {}}}", text.len()).into_bytes(), vec!["a warning".to_string()])
    };
    let blocks = decl(json!({"note_form": "blocks", "page_keys": ["toc"]}));
    let built = build_with(&vault, &VaultSettings::default(), &sink, &blocks, &no_render, Docs { make: Some(&make), render_version: "", overlay: None }, &mut HashCache::default()).unwrap();
    let entries = built.plan.page(0).entries;
    let note = entries.iter().find(|e| e.key == "A.md").unwrap();
    assert_eq!((note.size, note.sha256.as_str()), (12, crate::digest::sha256_hex(b"{\"text\": 24}").as_str()), "the size and the hash are those of the JSON");
    assert!(built.warnings.iter().any(|w| w == "A.md: a warning"), "{:?}", built.warnings);
    // the tree may name the chosen notes and the files they show, and nothing else; the sink's page keys are passed
    let (_, notes, files, keys) = &seen.borrow()[0];
    assert_eq!((notes.as_slice(), files.as_slice(), keys.as_slice()), (["A.md".to_string(), "B.md".to_string()].as_slice(), ["pic.png".to_string()].as_slice(), ["toc".to_string()].as_slice()));
    // a sink that wants Markdown gets the file, whatever the function
    let plain = build_with(&vault, &VaultSettings::default(), &sink, &decl(json!({})), &no_render, Docs { make: Some(&make), render_version: "", overlay: None }, &mut HashCache::default()).unwrap();
    let a = plain.plan.page(0).entries.into_iter().find(|e| e.key == "A.md").unwrap();
    assert_eq!(a.sha256, crate::digest::sha256_hex(&std::fs::read(dir.join("A.md")).unwrap()));
}

// spec: MERM-025
#[test]
fn merm_025_the_hash_of_a_picture_is_of_the_renderer_version_and_the_source_not_of_the_bytes() {
    let dir = TestDir::new("sinks-render-version");
    std::fs::write(dir.join("D.md"), "```mermaid\ngraph TD; A-->B\n```\n").unwrap();
    let vault = Vault::open(dir.path()).unwrap();
    let render = |_: &str, _: &str| Some(("png", b"BYTES".to_vec()));
    let hash_with = |version: &str, render: super::choose::Render| {
        let built = build_with(&vault, &VaultSettings::default(), &rules(|r| r.all_notes = true), &decl(json!({})), render, Docs { make: None, render_version: version, overlay: None }, &mut HashCache::default()).unwrap();
        built.plan.page(0).entries.into_iter().find(|e| e.kind == EntryKind::Render).unwrap().source_sha256.unwrap()
    };
    let v1 = hash_with("mermaid-png v1", &render);
    assert_eq!(v1, crate::digest::sha256_hex(b"mermaid-png v1\ngraph TD; A-->B"));
    assert_eq!(v1, hash_with("mermaid-png v1", &|_: &str, _: &str| Some(("png", b"OTHER BYTES".to_vec()))), "the bytes do not matter");
    assert_ne!(v1, hash_with("mermaid-png v2", &render), "a new version is another hash");
    assert_eq!(crate::actions::sink::render_version(), format!("mermaid-png v{}", crate::mermaid::png::RENDERER_VERSION));
}

pub(super) fn with_values(mut s: SinkSettings, values: serde_json::Value) -> SinkSettings {
    s.values = values.as_object().unwrap().clone();
    s
}

fn note_keys(b: &Built) -> Vec<String> {
    let mut out: Vec<String> = keys(b).into_iter().filter(|(_, k)| *k == EntryKind::Note).map(|(k, _)| k).collect();
    out.sort();
    out
}

// spec: EXT-152
#[test]
fn ext_152_home_keys_chooses_the_notes_of_the_union_of_the_homes_and_none_outside() {
    let dir = TestDir::new("sinks-choose-homes");
    let vault = vault_of(&dir, &[("Team/A.md", "# A\n"), ("Teams/B.md", "# B\n"), ("Ops/Infra/C.md", "# C\n"), ("Other/D.md", "# D\n"), ("Root.md", "# R\n")]);
    let sink = |values: serde_json::Value| with_values(rules(|r| r.all_notes = true), values);
    let plan = |decl: &SinkDecl, s: &SinkSettings| note_keys(&build(&vault, &VaultSettings::default(), s, decl, &no_render, &mut HashCache::default()).unwrap());
    let listed = decl(json!({ "home_keys": "homes[].home" }));
    let two = sink(json!({ "homes": [{ "home": "Team" }, { "home": "/Ops/Infra/" }] }));
    assert_eq!(plan(&listed, &two), ["Ops/Infra/C.md", "Team/A.md"], "both homes, nothing of Teams, Other or the root");
    let built = build(&vault, &VaultSettings::default(), &two, &listed, &no_render, &mut HashCache::default()).unwrap();
    assert_eq!(built.chosen, 2, "the count is of the notes in the homes");
    // no rows, no key, or an empty folder: the whole vault
    for whole in [sink(json!({})), sink(json!({ "homes": [] })), sink(json!({ "homes": [{ "home": "Team" }, { "home": "" }] }))] {
        assert_eq!(plan(&listed, &whole).len(), 5, "{:?}", whole.values);
    }
    // a plain key
    let plain = decl(json!({ "home_keys": "home" }));
    assert_eq!(plan(&plain, &sink(json!({ "home": "Teams" }))), ["Teams/B.md"]);
    // without home_keys the plan is as it was: the host does not narrow it, whatever the settings hold
    let none = decl(json!({}));
    assert_eq!(plan(&none, &sink(json!({ "home": "Team", "homes": [{ "home": "Team" }] }))).len(), 5);
}

// spec: EXT-152
#[test]
fn ext_152_the_homes_are_read_from_a_plain_key_or_the_rows_of_a_list_and_the_marks_keep_the_home_convention() {
    use super::homes::{holds, homes_of, DEFAULT_KEY};
    use std::path::{Path, PathBuf};
    let values = |v: serde_json::Value| v.as_object().unwrap().clone();
    let rows = values(json!({ "homes": [{ "home": " Team/Infra/ " }, { "home": "Ops" }, { "other": 1 }, { "home": 5 }] }));
    assert_eq!(homes_of("homes[].home", &rows), [["Team", "Infra"].iter().collect::<PathBuf>(), PathBuf::from("Ops")], "trimmed, rows without a text home skipped");
    assert!(homes_of("homes[].home", &values(json!({ "homes": "x" }))).is_empty() && homes_of("nothing", &rows).is_empty());
    let (a, b) = (Path::new("Team").join("Infra").join("N.md"), Path::new("Teams").join("N.md"));
    let homes = homes_of("homes[].home", &rows);
    assert!(holds(&homes, &a) && !holds(&homes, &b), "a sibling with the same beginning is outside");
    assert!(holds(&[], &b) && holds(&homes_of(DEFAULT_KEY, &values(json!({ "home": "" }))), &b), "nothing, or an empty folder, is the whole vault");
    // the convention without home_keys: the plain key `home`
    let one = homes_of(DEFAULT_KEY, &values(json!({ "home": "Teams" })));
    assert!(holds(&one, &b) && !holds(&one, &a));
}

// spec: EXT-152, XWIKI-160
#[test]
fn ext_152_an_empty_list_reads_the_plain_key_named_like_the_field_and_one_row_wins() {
    use super::homes::homes_of;
    use std::path::PathBuf;
    let values = |v: serde_json::Value| v.as_object().unwrap().clone();
    let old = values(json!({ "home": "Work/Wiki" }));
    let expect = vec![["Work", "Wiki"].iter().collect::<PathBuf>()];
    assert_eq!(homes_of("homes[].home", &old), expect, "no list at all: the home of the old settings");
    assert_eq!(homes_of("homes[].home", &values(json!({ "home": "Work/Wiki", "homes": [] }))), expect, "an empty list too");
    assert_eq!(homes_of("homes[].home", &values(json!({ "home": "Work/Wiki", "homes": [{ "home": "Other" }] }))), vec![PathBuf::from("Other")], "a row wins, the plain key is ignored");
    // XWIKI-162: the rows with what else they say, for the list a person picks a home from
    let rows = values(json!({ "homes": [{ "home": "Team A", "space": "Main / A", "n": 3 }, { "home": "Team B", "space": " " }] }));
    assert_eq!(super::homes::rows_of("homes[].home", &rows), [(PathBuf::from("Team A"), "Main / A".to_string()), (PathBuf::from("Team B"), String::new())]);
    assert_eq!(super::homes::rows_of("home", &old), [(PathBuf::from("Work").join("Wiki"), String::new())], "a plain key says nothing else");
}

fn outside_of(b: &Built) -> Vec<(String, String)> {
    b.plan.outside.iter().map(|o| (o.key.clone(), o.sha256.clone())).collect()
}

// spec: EXT-156
#[test]
fn ext_156_outside_holds_the_notes_with_the_property_outside_every_home_by_key_and_hash() {
    let dir = TestDir::new("sinks-choose-outside");
    let moved = "---\nxwiki: true\n---\n# Moved\n";
    let off = "---\nxwiki: false\n---\n# Off\n";
    let empty = "---\nxwiki:\n---\n# Empty\n";
    let vault = vault_of(
        &dir,
        &[("Team/In.md", moved), ("Team/Plain.md", "# P\n"), ("Other/Moved.md", moved), ("Other/Off.md", off), ("Z/Empty.md", empty), ("Other/Plain.md", "# plain\n"), ("Other/Other.md", "---\nwiki: true\n---\nx\n"), ("Root.md", moved)],
    );
    let sink = with_values(rules(|r| r.all_notes = true), json!({ "homes": [{ "home": "Team" }] }));
    let declared = decl(json!({ "home_keys": "homes[].home", "note_property": "xwiki" }));
    let mut cache = HashCache::default();
    let built = build(&vault, &VaultSettings::default(), &sink, &declared, &no_render, &mut cache).unwrap();
    let hash_of = |name: &str| crate::digest::sha256_hex(&std::fs::read(dir.join(name)).unwrap());
    let expect: Vec<(String, String)> = ["Other/Moved.md", "Other/Off.md", "Root.md", "Z/Empty.md"].iter().map(|k| (k.to_string(), hash_of(k))).collect();
    assert_eq!(outside_of(&built), expect, "the notes with the property, any value, outside the home: no note without it, none inside, sorted by key");
    assert!(!built.plan.outside_truncated);
    assert_eq!(note_keys(&built), ["Team/In.md", "Team/Plain.md"], "they are no entries of the plan");
    assert_eq!(built.plan.page(0).total, 2);
    assert_eq!(cache.hashed, 0, "the plan's two notes and the four outside are hashed from their gated text in memory, no file is read (EXT-159)");
    // the same plan again reads nothing
    let again = build(&vault, &VaultSettings::default(), &sink, &declared, &no_render, &mut cache).unwrap();
    assert_eq!((outside_of(&again), cache.hashed), (expect, 0));
    // without home_keys, without the property key, or with a home that is the whole vault: none
    for none in [decl(json!({ "note_property": "xwiki" })), decl(json!({ "home_keys": "homes[].home" }))] {
        assert!(build(&vault, &VaultSettings::default(), &sink, &none, &no_render, &mut HashCache::default()).unwrap().plan.outside.is_empty());
    }
    let whole = with_values(rules(|r| r.all_notes = true), json!({ "homes": [{ "home": "" }] }));
    assert!(build(&vault, &VaultSettings::default(), &whole, &declared, &no_render, &mut HashCache::default()).unwrap().plan.outside.is_empty());
}

// spec: EXT-156
#[test]
fn ext_156_outside_is_capped_at_1000_by_key_with_a_flag() {
    let dir = TestDir::new("sinks-choose-outside-cap");
    let mut files: Vec<(String, String)> = (0..1001).map(|i| (format!("Out/n{i:04}.md"), "---\nxwiki: true\n---\n".to_string())).collect();
    files.push(("Team/In.md".into(), "# in\n".into()));
    let refs: Vec<(&str, &str)> = files.iter().map(|(k, t)| (k.as_str(), t.as_str())).collect();
    let vault = vault_of(&dir, &refs);
    let sink = with_values(rules(|r| r.all_notes = true), json!({ "home": "Team" }));
    let mut cache = HashCache::default();
    let built = build(&vault, &VaultSettings::default(), &sink, &decl(json!({ "home_keys": "home", "note_property": "xwiki" })), &no_render, &mut cache).unwrap();
    assert!(built.plan.outside_truncated);
    let keys: Vec<&str> = built.plan.outside.iter().map(|o| o.key.as_str()).collect();
    assert_eq!((keys.len(), keys[0], keys[999]), (1000, "Out/n0000.md", "Out/n0999.md"), "the first 1000 by key");
    assert_eq!(cache.hashed, 0, "the notes are hashed from their gated text in memory, no file is read (EXT-159)");
}

// spec: EXT-156
#[test]
fn ext_156_a_blocks_sink_gets_the_hash_of_the_tree_and_each_tree_is_built_once() {
    use super::choose::DocInputs;
    let dir = TestDir::new("sinks-choose-outside-blocks");
    let vault = vault_of(&dir, &[("Team/In.md", "# In\n[[Moved]]\n"), ("Other/Moved.md", "---\nxwiki: true\n---\n# Moved\n"), ("Other/Plain.md", "# p\n")]);
    let built_trees = std::cell::RefCell::new(Vec::new());
    let make = |_: &Vault, rel: &std::path::Path, text: &str, inputs: &DocInputs| {
        built_trees.borrow_mut().push((rel.to_path_buf(), inputs.notes.len()));
        (format!("tree:{}:{}", rel.display(), text.len()).into_bytes(), Vec::new())
    };
    let sink = with_values(rules(|r| r.all_notes = true), json!({ "home": "Team" }));
    let blocks = decl(json!({ "home_keys": "home", "note_property": "xwiki", "note_form": "blocks" }));
    let built = build_with(&vault, &VaultSettings::default(), &sink, &blocks, &no_render, Docs { make: Some(&make), render_version: "", overlay: None }, &mut HashCache::default()).unwrap();
    let moved = std::path::Path::new("Other").join("Moved.md");
    assert_eq!(
        outside_of(&built),
        [("Other/Moved.md".to_string(), crate::digest::sha256_hex(format!("tree:{}:{}", moved.display(), std::fs::read_to_string(dir.join(&moved)).unwrap().len()).as_bytes()))],
        "the hash is of the tree, as an entry of the plan has"
    );
    let trees = built_trees.borrow();
    assert_eq!(trees.len(), 2, "the plan's one tree and the one outside, no tree for a note without the property: {trees:?}");
    assert_eq!(trees[1], (moved, 1), "the tree outside names only what the plan has");
}

// spec: EXT-156, SITE-056
#[test]
fn ext_156_a_private_kind_note_is_named_only_when_the_rules_allow_that_kind() {
    let dir = TestDir::new("sinks-choose-outside-private");
    let vault = vault_of(&dir, &[("Team/In.md", "# in\n"), ("Other/Plain.md", "---\nxwiki: true\n---\n# p\n"), ("Other/Mail.md", "---\nxwiki: true\ntype: email\n---\nmail\n")]);
    let declared = decl(json!({ "home_keys": "home", "note_property": "xwiki" }));
    let names = |s: &SinkSettings| -> Vec<String> { build(&vault, &VaultSettings::default(), s, &declared, &no_render, &mut HashCache::default()).unwrap().plan.outside.into_iter().map(|o| o.key).collect() };
    let plain = with_values(rules(|r| r.all_notes = true), json!({ "home": "Team" }));
    assert_eq!(names(&plain), ["Other/Plain.md"], "the e-mail's name is not told");
    let allowed = with_values(
        rules(|r| {
            r.all_notes = true;
            r.private_types = vec!["email".into()];
        }),
        json!({ "home": "Team" }),
    );
    assert_eq!(names(&allowed), ["Other/Mail.md", "Other/Plain.md"], "listed once the sink's rules take e-mails");
}

// spec: XWIKI-182, EXT-331
#[test]
fn xwiki_182_a_ticked_note_is_in_the_plan_with_its_mark_in_memory_and_the_file_is_not_touched() {
    let dir = TestDir::new("sinks-choose-overlay");
    let vault = vault_of(&dir, &[("A.md", "---\nxwiki: true\n---\n[[B]]\n"), ("B.md", "# B\n")]);
    let sink = rules(|_| {});
    let d = decl(json!({"note_property": "xwiki"}));
    let before = std::fs::read(dir.join("B.md")).unwrap();
    let plain = build(&vault, &VaultSettings::default(), &sink, &d, &no_render, &mut HashCache::default()).unwrap();
    assert_eq!(keys(&plain).len(), 1, "B is not chosen: only A");
    let overlay = std::collections::HashMap::from([(std::path::PathBuf::from("B.md"), super::links::marked("# B\n", "xwiki"))]);
    let docs = Docs { make: None, render_version: "", overlay: Some(&overlay) };
    let with = build_with(&vault, &VaultSettings::default(), &sink, &d, &no_render, docs, &mut HashCache::default()).unwrap();
    assert_eq!(keys(&with).iter().map(|k| k.0.as_str()).collect::<Vec<_>>(), ["A.md", "B.md"]);
    let b = with.plan.page(0).entries.into_iter().find(|e| e.key == "B.md").unwrap();
    assert_eq!(b.sha256, crate::digest::sha256_hex(super::links::marked("# B\n", "xwiki").as_bytes()), "the hash is the one of the text with the mark");
    assert_eq!(std::fs::read(dir.join("B.md")).unwrap(), before, "nothing is written");
}

struct NoTargets;

impl crate::sink_doc::Targets for NoTargets {
    fn page(&mut self, _: &str) -> Option<String> {
        None
    }

    fn file(&mut self, _: &str) -> Option<crate::sink_doc::FileTarget> {
        None
    }

    fn drawn(&mut self, _: u32) -> bool {
        false
    }
}

// spec: OWN-020
#[test]
fn own_020_a_note_with_a_version_of_the_person_goes_to_a_sink_without_it_in_both_forms_and_one_with_a_marker_without_a_partner_does_not_go_at_all() {
    let dir = TestDir::new("sinks-own-020");
    let vault = vault_of(
        &dir,
        &[
            ("A.md", "# A\n\ntext\n\n<!-- shale: mine -->\n## h\nSECRET\n<!-- /shale: mine -->\n"),
            ("B.md", "# B\n\n![[A]]\n"),
            ("C.md", "# C\n\n<!-- shale: mine -->\nSECRET\n"),
            ("D.md", "# D\n\n  <!--shale: MINE -->  \nSECRET\n<!-- /shale: mine -->\n"),
        ],
    );
    let sink = rules(|r| r.all_notes = true);
    // the file form: the hash is the hash of what is sent, which has no version of the person's
    let built = build(&vault, &VaultSettings::default(), &sink, &decl(json!({})), &no_render, &mut HashCache::default()).unwrap();
    let entries = built.plan.page(0).entries;
    let key_list: Vec<&str> = entries.iter().map(|e| e.key.as_str()).collect();
    assert!(!key_list.contains(&"C.md"), "{key_list:?}");
    assert!(built.plan.left_out.iter().any(|l| l.key == "C.md" && l.reason.contains("line 3")), "{:?}", built.plan.left_out);
    assert!(built.warnings.iter().all(|w| !w.contains("C.md is not sent")), "said once, in the plan's list of what is left out: {:?}", built.warnings);
    let sha = |key: &str| entries.iter().find(|e| e.key == key).unwrap().sha256.clone();
    assert_eq!(sha("A.md"), crate::digest::sha256_hex(b"# A\n\ntext\n"));
    assert_eq!(sha("D.md"), crate::digest::sha256_hex(b"# D\n"));
    assert_eq!(sha("B.md"), crate::digest::sha256_hex(&std::fs::read(dir.join("B.md")).unwrap()), "a note without any is sent as it is");
    // the block form: no tree holds the text
    let trees = std::cell::RefCell::new(Vec::<String>::new());
    let make = |_: &Vault, _: &std::path::Path, text: &str, _: &DocInputs| {
        let built = crate::sink_doc::build(text, &[], &mut NoTargets);
        trees.borrow_mut().push(serde_json::to_string(&built.doc).unwrap());
        (serde_json::to_vec(&built.doc).unwrap(), built.warnings)
    };
    let blocks = decl(json!({"note_form": "blocks"}));
    let built = build_with(&vault, &VaultSettings::default(), &sink, &blocks, &no_render, Docs { make: Some(&make), render_version: "", overlay: None }, &mut HashCache::default()).unwrap();
    assert!(trees.borrow().iter().all(|t| !t.contains("SECRET")), "{:?}", trees.borrow());
    assert!(!built.plan.page(0).entries.iter().any(|e| e.key == "C.md"));
}

// spec: DATA-034, EXT-134
#[test]
fn data_034_a_note_that_could_not_be_read_stops_the_plan_because_a_page_made_from_it_would_look_deleted() {
    let dir = TestDir::new("sinks-choose-read-failed");
    let sink = rules(|r| r.all_notes = true);
    let fine = vault_of(&dir, &[("A.md", "# A\n")]);
    assert_eq!(note_keys(&build(&fine, &VaultSettings::default(), &sink, &decl(json!({})), &no_render, &mut HashCache::default()).unwrap()), ["A.md"]);
    drop(fine);
    let vault = vault_of(&dir, &[("A.md", "# A\n"), ("Bad.md", &format!("{}\n", crate::vault::PANIC_MARKER))]);
    let said = build(&vault, &VaultSettings::default(), &sink, &decl(json!({})), &no_render, &mut HashCache::default()).expect_err("nothing is pushed");
    assert!(said.contains("Bad.md") && said.contains("error in Shale") && said.contains("deleted"), "{said}");
}

/// Every byte a plan holds, entry by entry: (key, kind, title, the bytes a helper would be given).
fn plan_bytes(built: &Built) -> Vec<(String, EntryKind, String, Vec<u8>)> {
    let mut out = Vec::new();
    for e in built.plan.page(0).entries {
        let (_, entry) = built.plan.find(&e.key, e.block).expect("an entry of the page is in the plan");
        let bytes = match &entry.content {
            super::plan::Content::Memory(b) => b.clone(),
            super::plan::Content::File(path) => std::fs::read(path).unwrap(),
        };
        assert_eq!(entry.entry.sha256, crate::digest::sha256_hex(&bytes), "the hash of {} is of what is sent", e.key);
        out.push((e.key.clone(), e.kind.clone(), e.title.clone(), bytes));
    }
    out
}

/// A drawing that holds its source, so that a diagram that is drawn from a comment would show.
fn draws_its_source(_: &str, source: &str) -> Option<(&'static str, Vec<u8>)> {
    Some(("svg", source.as_bytes().to_vec()))
}

const COMMENTED: &str = "---\ntitle: T %%SECRET%%\nxwiki: true\n---\n# A %%SECRET%%\n\nmid %%SECRET%% KEEP and <!-- SECRET --> end\n%%\nSECRET\n%%\n\n- l %%SECRET%%\n> q <!-- SECRET -->\n\n| a |\n|---|\n| %%SECRET%% |\n\n%% ![[Hidden.png]] [[B]] %%\n\n%%\n```mermaid\ngraph SECRET\n```\n%%\n\n```mermaid\ngraph KEEPDIAGRAM\n```\n";

// spec: XWIKI-190, EXT-159
#[test]
fn xwiki_190_a_sink_in_the_block_form_is_sent_no_comment_no_diagram_and_no_file_of_a_comment_and_the_entry_hash_is_of_what_is_sent() {
    let dir = TestDir::new("sinks-comments-blocks");
    let vault = vault_of(&dir, &[("A.md", COMMENTED), ("B.md", "# B\n"), ("Hidden.png", "png")]);
    let sink = rules(|r| r.all_notes = true);
    let blocks = decl(json!({"note_form": "blocks"}));
    let docs = Docs { make: Some(&crate::sink_doc::make_json), render_version: "", overlay: None };
    let built = build_with(&vault, &VaultSettings::default(), &sink, &blocks, &draws_its_source, docs, &mut HashCache::default()).unwrap();
    let held = plan_bytes(&built);
    for (key, _, title, bytes) in &held {
        let text = String::from_utf8_lossy(bytes);
        assert!(!text.contains("SECRET") && !title.contains("SECRET"), "{key}: {text}");
    }
    let keys: Vec<(&str, &EntryKind)> = held.iter().map(|h| (h.0.as_str(), &h.1)).collect();
    assert!(!keys.iter().any(|k| k.0 == "Hidden.png"), "a file shown only inside a comment is not in the plan: {keys:?}");
    let renders: Vec<&(String, EntryKind, String, Vec<u8>)> = held.iter().filter(|h| h.1 == EntryKind::Render).collect();
    assert_eq!(renders.len(), 1, "only the diagram that is not in a comment is drawn: {keys:?}");
    assert!(String::from_utf8_lossy(&renders[0].3).contains("KEEPDIAGRAM") && renders[0].2 == "mermaid 1");
    let page = held.iter().find(|h| h.0 == "A.md").unwrap();
    assert!(String::from_utf8_lossy(&page.3).contains("KEEP"), "the text around the comments is sent");
    assert!(built.warnings.iter().all(|w| !w.contains("SECRET")), "{:?}", built.warnings);
}

// spec: XWIKI-190, EXT-159
#[test]
fn xwiki_190_a_note_with_a_comment_that_never_closes_is_not_sent_in_either_form_and_the_warning_names_the_line() {
    let dir = TestDir::new("sinks-comments-unclosed");
    let vault = vault_of(&dir, &[("A.md", "# A\n\nfine\n\nthen %% SECRET\nand on\n"), ("B.md", "# B\n\nsee ![[pic.png]]\n"), ("pic.png", "png")]);
    let sink = rules(|r| r.all_notes = true);
    let docs = || Docs { make: Some(&crate::sink_doc::make_json), render_version: "", overlay: None };
    for (form, docs) in [("markdown", Docs::default()), ("blocks", docs())] {
        let built = build_with(&vault, &VaultSettings::default(), &sink, &decl(json!({"note_form": form})), &no_render, docs, &mut HashCache::default()).unwrap();
        assert_eq!(note_keys(&built), ["B.md"], "{form}");
        assert!(built.plan.left_out.iter().any(|l| l.key == "A.md" && l.reason.contains("line 5") && l.reason.contains("%%")), "{form}: {:?}", built.plan.left_out);
        assert!(built.warnings.iter().all(|w| !w.contains("SECRET")) && built.plan.left_out.iter().all(|l| !l.reason.contains("SECRET")), "{:?}", built.warnings);
        // a push of only this note says why, not that it is no note of the push
        let why = built.plan.check_only(&["A.md".to_string()]).unwrap_err();
        assert!(why.starts_with("only: A.md is not sent: ") && why.contains("line 5"), "{form}: {why}");
        assert!(built.plan.check_only(&["Nowhere.md".to_string()]).unwrap_err().contains("is not a note of this push"));
    }
}

// spec: XWIKI-190, EXT-156
#[test]
fn xwiki_190_the_hash_of_a_note_outside_the_homes_is_the_hash_the_plan_gives_and_a_note_that_is_refused_is_not_listed() {
    let dir = TestDir::new("sinks-comments-outside");
    let outside = "---\nxwiki: true\n---\n# Out %%SECRET%%\n\nbody <!-- SECRET --> KEEP\n";
    let vault = vault_of(&dir, &[("Team/In.md", "# in\n"), ("Other/Moved.md", outside), ("Other/Bad.md", "---\nxwiki: true\n---\nx %% SECRET\n")]);
    let blocks = decl(json!({ "home_keys": "home", "note_property": "xwiki", "note_form": "blocks" }));
    let docs = || Docs { make: Some(&crate::sink_doc::make_json), render_version: "", overlay: None };
    let away = with_values(rules(|r| r.all_notes = true), json!({ "home": "Team" }));
    let built = build_with(&vault, &VaultSettings::default(), &away, &blocks, &no_render, docs(), &mut HashCache::default()).unwrap();
    let listed: Vec<(String, String)> = built.plan.outside.iter().map(|o| (o.key.clone(), o.sha256.clone())).collect();
    // the same note inside the home gives the entry whose hash this is
    let home = with_values(rules(|r| r.all_notes = true), json!({ "home": "Other" }));
    let inside = build_with(&vault, &VaultSettings::default(), &home, &blocks, &no_render, docs(), &mut HashCache::default()).unwrap();
    let entry = inside.plan.page(0).entries.into_iter().find(|e| e.key == "Other/Moved.md").unwrap();
    assert_eq!(listed, [("Other/Moved.md".to_string(), entry.sha256)]);
    assert!(built.warnings.iter().any(|w| w.contains("Other/Bad.md") && w.contains("line 4")), "{:?}", built.warnings);
}

// spec: EXT-159, XWIKI-190
#[test]
fn ext_159_a_sink_in_the_file_form_is_sent_the_text_without_comments_and_the_hash_is_of_those_bytes() {
    let dir = TestDir::new("sinks-comments-file");
    let commented = COMMENTED.replace("title: T %%SECRET%%", "title: T");
    let vault = vault_of(&dir, &[("A.md", commented.as_str()), ("B.md", "# B\n\nplain %% a comment %%\n"), ("C.md", "# C\n\nno comment here\n"), ("Hidden.png", "png")]);
    let sink = rules(|r| r.all_notes = true);
    let built = build(&vault, &VaultSettings::default(), &sink, &decl(json!({})), &draws_its_source, &mut HashCache::default()).unwrap();
    let held = plan_bytes(&built);
    let get = |key: &str| held.iter().find(|h| h.0 == key).unwrap_or_else(|| panic!("{key} is in the plan: {:?}", held.iter().map(|h| &h.0).collect::<Vec<_>>())).3.clone();
    for (key, _, _, bytes) in &held {
        assert!(!String::from_utf8_lossy(bytes).contains("SECRET"), "{key}");
    }
    assert!(String::from_utf8_lossy(&get("A.md")).contains("KEEP") && !held.iter().any(|h| h.0 == "Hidden.png"), "text around the comments stays, a file of a comment is not sent");
    assert_eq!(get("B.md"), b"# B\n\nplain \n", "the comment is taken out, the line stays");
    // a note without a comment is the same bytes as its file
    let c = built.plan.page(0).entries.into_iter().find(|e| e.key == "C.md").unwrap();
    assert_eq!(c.sha256, crate::digest::sha256_hex(&std::fs::read(dir.join("C.md")).unwrap()));
    let (_, entry) = built.plan.find("C.md", None).unwrap();
    assert!(matches!(&entry.content, super::plan::Content::Memory(b) if *b == std::fs::read(dir.join("C.md")).unwrap()), "a note is sent from memory, with the bytes of the file the index read");
    assert!(built.warnings.iter().all(|w| !w.contains("SECRET")), "{:?}", built.warnings);
}

// spec: EXT-159, EXT-156
#[test]
fn ext_159_the_hash_outside_the_homes_of_a_note_in_the_file_form_is_the_hash_of_the_text_that_is_sent() {
    let dir = TestDir::new("sinks-comments-outside-file");
    let vault = vault_of(&dir, &[("Team/In.md", "# in\n"), ("Other/Moved.md", "---\nxwiki: true\n---\n# M\n\nbody %%SECRET%% KEEP\n"), ("Other/Open.md", "---\nxwiki: true\n---\nx <!-- SECRET\n")]);
    let declared = decl(json!({ "home_keys": "home", "note_property": "xwiki" }));
    let away = with_values(rules(|r| r.all_notes = true), json!({ "home": "Team" }));
    let built = build(&vault, &VaultSettings::default(), &away, &declared, &no_render, &mut HashCache::default()).unwrap();
    let listed: Vec<(String, String)> = built.plan.outside.iter().map(|o| (o.key.clone(), o.sha256.clone())).collect();
    assert_eq!(listed, [("Other/Moved.md".to_string(), crate::digest::sha256_hex(b"---\nxwiki: true\n---\n# M\n\nbody  KEEP\n"))]);
    assert!(built.warnings.iter().any(|w| w.contains("Other/Open.md") && w.contains("line 4")), "{:?}", built.warnings);
}

// spec: EXT-159
#[test]
fn ext_159_no_sink_of_any_manifest_is_sent_a_comment_in_either_form_of_a_note() {
    let mut declared: Vec<(String, SinkDecl)> = Vec::new();
    for entry in std::fs::read_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("crates")).unwrap().flatten() {
        let Ok(text) = std::fs::read_to_string(entry.path().join("manifest.toml")) else { continue };
        // (read as at an install: a label may be a key of the add-on's own texts, EXT-581)
        let folder = entry.file_name().to_string_lossy().into_owned();
        let package = Package::downloaded(entry.path(), folder.strip_prefix("shale-addon-").unwrap_or(&folder));
        let manifest = check_manifest(&text, &package).unwrap_or_else(|e| panic!("{}: {e}", entry.path().display()));
        declared.extend(manifest.sinks.into_iter().map(|d| (format!("{}/{}", manifest.id, d.id), d)));
    }
    assert!(!declared.is_empty(), "no manifest of the crates declares a sink: the test would prove nothing");
    let dir = TestDir::new("sinks-comments-every-sink");
    let body = COMMENTED.replace("title: T %%SECRET%%", "title: T");
    let vault = vault_of(&dir, &[("A.md", body.as_str()), ("B.md", "# B\n\n[[A]] and ![[Hidden.png]] <!-- SECRET -->\n"), ("Hidden.png", "png")]);
    for (name, decl) in declared {
        for form in [shale_source_protocol::NoteForm::Markdown, shale_source_protocol::NoteForm::Blocks] {
            let sink = SinkSettings { enabled: true, all_confirmed: true, ..rules(|r| r.all_notes = true) };
            let decl = SinkDecl { note_form: form.clone(), ..decl.clone() };
            let docs = Docs { make: Some(&crate::sink_doc::make_json), render_version: "", overlay: None };
            let built = build_with(&vault, &VaultSettings::default(), &sink, &decl, &draws_its_source, docs, &mut HashCache::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
            let held = plan_bytes(&built);
            if decl.reads.is_empty() || decl.reads.contains(&shale_source_protocol::SinkRead::Notes) {
                assert!(held.iter().any(|h| h.1 == EntryKind::Note), "{name} {form:?}: the plan has notes");
            }
            for (key, _, title, bytes) in &held {
                assert!(!String::from_utf8_lossy(bytes).contains("SECRET") && !title.contains("SECRET") && !key.contains("SECRET"), "{name} {form:?}: {key}");
            }
            assert!(built.plan.outside.iter().all(|o| !o.key.contains("SECRET")) && built.warnings.iter().all(|w| !w.contains("SECRET")), "{name}");
        }
    }
}

const DRAWING: &str = "---\n\nexcalidraw-plugin: parsed\n---\n# Excalidraw Data\n\n## Text Elements\n%%\nSECRET\n%%\n";

// spec: EXT-159, XWIKI-190
#[test]
fn ext_159_a_drawing_note_is_refused_in_both_forms_and_a_comment_sign_in_the_properties_refuses_the_file_form_only() {
    let dir = TestDir::new("sinks-comments-strict");
    let marker = "# Q\n\nKEEP <!-- shale: SECRET --> <!-- dataflow:x SECRET --> %% ` %% x %%SECRET%% `y`\n\n<!-- shale-table SECRET -->\n| a |\n|---|\n| 1 |\n";
    let vault = vault_of(&dir, &[("Foo.md", DRAWING), ("P.md", "---\ntitle: T %%SECRET%%\n---\nbody KEEPP\n"), ("Q.md", marker)]);
    let sink = rules(|r| r.all_notes = true);
    let docs = || Docs { make: Some(&crate::sink_doc::make_json), render_version: "", overlay: None };
    for (form, docs) in [("markdown", Docs::default()), ("blocks", docs())] {
        let built = build_with(&vault, &VaultSettings::default(), &sink, &decl(json!({"note_form": form})), &draws_its_source, docs, &mut HashCache::default()).unwrap();
        let held = plan_bytes(&built);
        let left = |key: &str| built.plan.left_out.iter().find(|l| l.key == key).map(|l| l.reason.clone());
        assert!(left("Foo.md").is_some_and(|r| r.contains("Excalidraw") && !r.contains("SECRET")), "{form}: {:?}", built.plan.left_out);
        assert_eq!(left("P.md").is_some(), form == "markdown", "{form}: the file form is refused for the line of its properties: {:?}", built.plan.left_out);
        if form == "markdown" {
            assert!(left("P.md").is_some_and(|r| r.starts_with("line 2 of its properties")));
        }
        for (key, _, title, bytes) in &held {
            assert!(!String::from_utf8_lossy(bytes).contains("SECRET") && !title.contains("SECRET"), "{form}: {key}");
        }
        let q = String::from_utf8_lossy(&held.iter().find(|h| h.0 == "Q.md").unwrap().3).into_owned();
        assert!(q.contains("KEEP"), "{form}: {q}");
        assert!(built.plan.check_only(&["Foo.md".to_string()]).unwrap_err().contains("Excalidraw"));
    }
}

// spec: EXT-159, EXT-156
#[test]
fn ext_159_the_hash_outside_the_homes_is_of_the_text_the_strict_gate_passes_and_a_refused_note_is_not_listed() {
    let dir = TestDir::new("sinks-comments-outside-strict");
    let vault = vault_of(
        &dir,
        &[
            ("Team/In.md", "# in\n"),
            ("Other/Moved.md", "---\nxwiki: true\n---\nKEEP <!-- shale: SECRET --> `y` %% ` %% z %%SECRET%% `y`\n"),
            ("Other/Props.md", "---\nxwiki: true\ntitle: a %%SECRET%%\n---\nbody\n"),
            ("Other/Draw.md", "---\nxwiki: true\nexcalidraw-plugin: parsed\n---\n%%\nSECRET\n%%\n"),
        ],
    );
    let declared = decl(json!({ "home_keys": "home", "note_property": "xwiki" }));
    let away = with_values(rules(|r| r.all_notes = true), json!({ "home": "Team" }));
    let built = build(&vault, &VaultSettings::default(), &away, &declared, &no_render, &mut HashCache::default()).unwrap();
    let listed: Vec<(String, String)> = built.plan.outside.iter().map(|o| (o.key.clone(), o.sha256.clone())).collect();
    let expected = "---\nxwiki: true\n---\nKEEP  `y`  z  `y`\n";
    // (the second round takes out what the backtick of the first comment hid)
    assert_eq!(listed.len(), 1, "{listed:?} {:?}", built.warnings);
    assert_eq!(listed[0].0, "Other/Moved.md");
    assert_eq!(listed[0].1, crate::digest::sha256_hex(expected.as_bytes()), "the hash is of the text without any comment");
    for key in ["Other/Props.md", "Other/Draw.md"] {
        assert!(built.warnings.iter().any(|w| w.starts_with(key) && w.contains("not listed") && !w.contains("SECRET")), "{key}: {:?}", built.warnings);
    }
}

// spec: EXT-159, XWIKI-190
#[test]
fn ext_159_a_file_shown_only_where_the_gate_took_the_link_out_is_not_in_the_plan_the_tree_or_the_files_of_a_note() {
    let dir = TestDir::new("sinks-comments-files");
    let vault = vault_of(
        &dir,
        &[
            ("A.md", "# A\n\nKEEP <!-- shale: ![[H1.png]] -->\n"),
            ("B.md", "# B\n\nKEEP\n\n<!-- shale: mine -->\n![[H2.png]]\n<!-- /shale: mine -->\n"),
            ("C.md", "# C\n\n%% ` %% x %%![[H3.png]]%% `y`\n\nKEEP\n"),
            ("D.md", "# D\n\n![[H4.png]] %% never closed\n"),
            ("E.md", "# E\n\n![[S.png]]\n"),
            ("F.md", "# F\n\nKEEP <!-- shale: ![[S.png]] -->\n"),
            ("H1.png", "one"),
            ("H2.png", "two"),
            ("H3.png", "three"),
            ("H4.png", "four"),
            ("S.png", "shared"),
        ],
    );
    let sink = rules(|r| r.all_notes = true);
    let docs = || Docs { make: Some(&crate::sink_doc::make_json), render_version: "", overlay: None };
    for (form, docs) in [("markdown", Docs::default()), ("blocks", docs())] {
        let built = build_with(&vault, &VaultSettings::default(), &sink, &decl(json!({"note_form": form})), &no_render, docs, &mut HashCache::default()).unwrap();
        let held = plan_bytes(&built);
        let files: Vec<&str> = held.iter().filter(|h| h.1 == EntryKind::File).map(|h| h.0.as_str()).collect();
        assert_eq!(files, ["S.png"], "{form}: only the file that a visible link shows");
        for (key, _, _, bytes) in held.iter().filter(|h| h.1 == EntryKind::Note) {
            let text = String::from_utf8_lossy(bytes);
            assert!(!text.contains("H1.png") && !text.contains("H2.png") && !text.contains("H3.png") && !text.contains("H4.png"), "{form}: {key}: {text}");
            assert!(key != "F.md" || !text.contains("S.png"), "{form}: F does not show it: {text}");
        }
        // a push of only one note serves the files that note shows
        assert!(built.plan.open_only(&["E.md".to_string()]).contains("S.png"), "{form}");
        for note in ["A.md", "B.md", "C.md", "D.md", "F.md"] {
            let allowed = built.plan.open_only(&[note.to_string()]);
            assert!(allowed.len() == 1 && !allowed.iter().any(|k| k.ends_with(".png")), "{form}: {note}: {allowed:?}");
        }
        assert!(built.plan.left_out.iter().any(|l| l.key == "D.md"), "{form}: the refused note is left out");
    }
}

// spec: EXT-159
#[test]
fn ext_159_a_note_is_sent_from_memory_as_the_gated_text_of_the_index_also_when_its_file_changed_after_the_index_was_read() {
    let dir = TestDir::new("sinks-comments-memory");
    let moved = "---\nxwiki: true\n---\n# M\n\nbody KEEP\n";
    let vault = vault_of(&dir, &[("Team/In.md", "# in\n"), ("A.md", "# A\n\nKEEP\n"), ("Other/Moved.md", moved)]);
    // the files change after the index was read and now hold a comment
    std::fs::write(dir.join("A.md"), "# A\n\nKEEP %%SECRET%%\n").unwrap();
    std::fs::write(dir.join("Other/Moved.md"), "---\nxwiki: true\n---\n# M\n\nbody KEEP %%SECRET%%\n").unwrap();
    let declared = decl(json!({ "home_keys": "home", "note_property": "xwiki" }));
    let sink = with_values(rules(|r| r.all_notes = true), json!({ "home": "Team" }));
    let built = build(&vault, &VaultSettings::default(), &sink, &declared, &no_render, &mut HashCache::default()).unwrap();
    assert_eq!(note_keys(&built), ["Team/In.md"], "A.md is outside the home Team");
    let all = build(&vault, &VaultSettings::default(), &rules(|r| r.all_notes = true), &decl(json!({})), &no_render, &mut HashCache::default()).unwrap();
    let held = plan_bytes(&all);
    let a = held.iter().find(|h| h.0 == "A.md").unwrap();
    assert_eq!(a.3, b"# A\n\nKEEP\n", "the bytes are those of the index text, gated, not of the file now");
    let entry = all.plan.page(0).entries.into_iter().find(|e| e.key == "A.md").unwrap();
    assert_eq!((entry.size, entry.sha256), (a.3.len() as u64, crate::digest::sha256_hex(&a.3)));
    assert!(held.iter().all(|h| !String::from_utf8_lossy(&h.3).contains("SECRET")));
    // the hash of a note outside the homes is of the same text
    let listed: Vec<(String, String)> = built.plan.outside.iter().map(|o| (o.key.clone(), o.sha256.clone())).collect();
    assert_eq!(listed, [("Other/Moved.md".to_string(), crate::digest::sha256_hex(moved.as_bytes()))]);
}

// spec: EXT-159, XWIKI-190
#[test]
fn ext_159_a_note_with_a_comment_that_holds_a_sign_nothing_closes_is_left_out_with_its_reason_and_nothing_of_it_is_in_the_plan() {
    let dir = TestDir::new("sinks-comments-holds");
    let vault = vault_of(&dir, &[("A.md", "# A\n\n![[H.png]]\n\nx <!-- a <!-- b --> SECRET -->\n"), ("B.md", "# B\n\nKEEP\n"), ("H.png", "png")]);
    let sink = rules(|r| r.all_notes = true);
    let docs = || Docs { make: Some(&crate::sink_doc::make_json), render_version: "", overlay: None };
    for (form, docs) in [("markdown", Docs::default()), ("blocks", docs())] {
        let built = build_with(&vault, &VaultSettings::default(), &sink, &decl(json!({"note_form": form})), &draws_its_source, docs, &mut HashCache::default()).unwrap();
        let reason = built.plan.left_out.iter().find(|l| l.key == "A.md").map(|l| l.reason.clone()).unwrap_or_default();
        assert!(reason.contains("in line 5 ") && reason.contains("holds") && !reason.contains("SECRET"), "{form}: {reason}");
        let held = plan_bytes(&built);
        assert_eq!(held.iter().map(|h| h.0.as_str()).collect::<Vec<_>>(), ["B.md"], "{form}: nothing of A.md, not its picture either");
        assert!(held.iter().all(|h| !String::from_utf8_lossy(&h.3).contains("SECRET")) && built.warnings.iter().all(|w| !w.contains("SECRET")), "{form}");
        assert!(built.plan.check_only(&["A.md".to_string()]).unwrap_err().contains("is not sent"), "{form}");
    }
}

// spec: EXT-134, #1488
#[test]
fn ext_134_a_note_that_cannot_be_read_is_not_sent_and_the_warnings_name_it_once_with_its_reason() {
    let dir = TestDir::new("sinks-choose-unreadable");
    std::fs::write(dir.join("Bad.md"), crate::markdown::export_unreadable_tests::DAMAGED).unwrap();
    let vault = vault_of(&dir, &[("A.md", "# A\n")]);
    let built = build(&vault, &VaultSettings::default(), &rules(|r| r.all_notes = true), &decl(json!({})), &no_render, &mut HashCache::default()).unwrap();
    assert_eq!(keys(&built), [("A.md".to_string(), EntryKind::Note)]);
    // (removing `chosen.unreadable_words` in `choose::build_with` sends nothing and says nothing)
    let said: Vec<&String> = built.warnings.iter().filter(|w| w.contains("“Bad.md”")).collect();
    assert_eq!(said.len(), 1, "{:?}", built.warnings);
    assert!(said[0].contains(&vault.notes[std::path::Path::new("Bad.md")].unreadable.clone().unwrap()), "{said:?}");
}

// spec: EXT-331, OWN-020, EXT-159
#[test]
fn ext_331_the_overlay_text_of_a_ticked_note_goes_through_the_gate_in_both_forms_and_an_unclosed_marker_leaves_the_note_out() {
    let dir = TestDir::new("sinks-choose-overlay-gate");
    let vault = vault_of(&dir, &[("B.md", "# B\n"), ("C.md", "# C\n")]);
    let ticked = "# B\n\nKEEP %%SECRET%% here\n\n%%\n```mermaid\ngraph SECRET\n```\n%%\n\n<!-- shale: mine -->\nSECRET\n<!-- /shale: mine -->\n\n```mermaid\ngraph KEEPDIAGRAM\n```\n\n<!-- shale: check 1 sha256-64 a:0123456789abcdef -->\n";
    let open = "# C\n\nKEEP\n\n<!-- shale: mine -->\nSECRET\n";
    let overlay = std::collections::HashMap::from([(std::path::PathBuf::from("B.md"), super::links::marked(ticked, "xwiki")), (std::path::PathBuf::from("C.md"), super::links::marked(open, "xwiki"))]);
    let sink = rules(|_| {});
    for form in ["markdown", "blocks"] {
        let make: Option<super::choose::MakeDoc> = if form == "blocks" { Some(&crate::sink_doc::make_json) } else { None };
        let docs = Docs { make, render_version: "", overlay: Some(&overlay) };
        let built = build_with(&vault, &VaultSettings::default(), &sink, &decl(json!({"note_property": "xwiki", "note_form": form})), &draws_its_source, docs, &mut HashCache::default()).unwrap();
        // the break: let `build_pass` give the gate `&note.text` in place of the overlay's text (`docs.text_of`): B holds none of its text and C, whose file is clean, is sent
        assert_eq!(note_keys(&built), ["B.md"], "{form}: C has a marker of a version without its partner and is not sent");
        assert!(built.plan.left_out.iter().any(|l| l.key == "C.md" && l.reason.contains("without its partner") && !l.reason.contains("SECRET")), "{form}: {:?}", built.plan.left_out);
        let held = plan_bytes(&built);
        for (key, _, title, bytes) in &held {
            let text = String::from_utf8_lossy(bytes);
            assert!(!text.contains("SECRET") && !text.contains("shale: check") && !text.contains("shale: mine") && !title.contains("SECRET"), "{form}: {key}: {text}");
        }
        let b = held.iter().find(|h| h.0 == "B.md").unwrap();
        let text = String::from_utf8_lossy(&b.3);
        assert!(text.contains("KEEP"), "{form}: the text around what is private is sent: {text}");
        if form == "markdown" {
            assert!(text.contains("xwiki: true"), "the marked text is what is sent: {text}");
        }
        let renders: Vec<&(String, EntryKind, String, Vec<u8>)> = held.iter().filter(|h| h.1 == EntryKind::Render).collect();
        assert!(renders.len() == 1 && String::from_utf8_lossy(&renders[0].3).contains("KEEPDIAGRAM"), "{form}: no diagram is drawn from the comment");
    }
}

// spec: EXT-156, EXT-331
#[test]
fn ext_331_the_hash_of_a_note_outside_the_homes_is_of_its_overlay_text_when_there_is_one() {
    let dir = TestDir::new("sinks-choose-overlay-outside");
    let vault = vault_of(&dir, &[("Team/In.md", "# in\n"), ("Other/Moved.md", "# moved\n"), ("Other/Own.md", "---\nxwiki: true\n---\nthe text of the file\n")]);
    let moved = "---\nxwiki: true\n---\nthe overlay KEEP %%SECRET%%\n";
    let own = "---\nxwiki: true\n---\nthe overlay text of the other note\n";
    let overlay = std::collections::HashMap::from([(std::path::PathBuf::from("Other/Moved.md"), moved.to_string()), (std::path::PathBuf::from("Other/Own.md"), own.to_string())]);
    let away = with_values(rules(|r| r.all_notes = true), json!({ "home": "Team" }));
    let declared = decl(json!({ "home_keys": "home", "note_property": "xwiki" }));
    let built = build_with(&vault, &VaultSettings::default(), &away, &declared, &no_render, Docs { make: None, render_version: "", overlay: Some(&overlay) }, &mut HashCache::default()).unwrap();
    let listed: Vec<(String, String)> = built.plan.outside.iter().map(|o| (o.key.clone(), o.sha256.clone())).collect();
    let gated = super::stripped::gate_file(moved).unwrap().text;
    // the break: let `outside::of` take `&note.text` in place of `ctx.docs.text_of(rel, &note.text)` where it makes the hash (and where it looks for the property): the file's text is hashed, and a note whose file has no property is not listed
    assert_eq!(listed, [("Other/Moved.md".to_string(), crate::digest::sha256_hex(gated.as_bytes())), ("Other/Own.md".to_string(), crate::digest::sha256_hex(own.as_bytes()))]);
}

// spec: EXT-204, EXT-159
#[test]
fn ext_204_a_chosen_note_that_gets_an_unclosed_comment_and_a_note_outside_the_homes_that_the_gate_refuses_are_left_out_not_gone() {
    let dir = TestDir::new("sinks-left-out-told");
    let vault = vault_of(&dir, &[("Team/In.md", "# in\n"), ("Team/Open.md", "# Open\n\nthen %% SECRET\nand on\n"), ("Other/Bad.md", "---\nxwiki: true\n---\nx %% SECRET\n"), ("Other/Fine.md", "---\nxwiki: true\n---\nfine\n")]);
    let declared = decl(json!({ "home_keys": "home", "note_property": "xwiki" }));
    let away = with_values(rules(|r| r.all_notes = true), json!({ "home": "Team" }));
    let built = build(&vault, &VaultSettings::default(), &away, &declared, &no_render, &mut HashCache::default()).unwrap();
    assert_eq!(note_keys(&built), ["Team/In.md"], "the note with the comment that never closes is not in the plan");
    // the break: take the `refused.push(key)` out of `outside::of` and the note outside the homes that the gate refuses is not told
    assert_eq!(built.plan.left_out_notes(), ["Other/Bad.md", "Team/Open.md"]);
    assert_eq!(built.plan.outside.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(), ["Other/Fine.md"], "a note that is refused is not listed as outside, as before");
}
