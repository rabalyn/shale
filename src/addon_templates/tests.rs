//! The templates of add-ons (EXT-127, EXT-128, EXT-131, EXT-153, TPL-021, TPL-062, TPL-065) without a window: a shipped helper with a manifest
//! in a temporary folder, the sink of the vault switched on or off, and what the engine gets. The add-on here is a made-up "wiki" add-on: the
//! core names none.
#![cfg(test)]

use super::*;
use crate::extension::package::installer::{BundledInstaller, Kind};
use crate::extension::package::target::Target;
use crate::sinks::settings::SinkSettings;
use crate::templates::{self as tpl, Context, Mode, Stamp};
use std::path::Path;

const MANIFEST: &str = r#"
id = "wiki"
version = "0.1.0"
name = "Wiki"

[protocol]
min = "1.0"
max = "1.1"

[[sinks]]
id = "push"
name = "Push to a wiki"
push_label = "Push to the wiki"
choose = "publish_rules"
note_property = "wiki"

[[templates]]
id = "simple"
name = "Simple page"
group = "Wiki"
file = "templates/simple.md"
needs_sink = "push"
front_keys = ["wiki-layout"]
text = '''---
template:
  name: Simple page
  kind: new-note
wiki-layout: simple
wiki: true
publish: true
title: {{title}}
---
Body
'''

[[templates]]
id = "free"
name = "Free page"
group = "Wiki"
file = "templates/free.md"
text = "---\ntemplate:\n  kind: new-note\n---\nFree\n"

[[templates]]
id = "bad"
name = "Bad"
group = "Wiki"
file = "../bad.md"
text = "x"
"#;

struct Rig {
    dir: test_dir::TestDir,
    installer: BundledInstaller,
}

fn rig(tag: &str, manifest: &str, files: &[(&str, &str)]) -> Rig {
    crate::addon_templates::invalidate();
    let dir = test_dir::TestDir::new(&format!("addon-templates-{tag}"));
    let target = Target::current().expect("a system with packages");
    std::fs::write(dir.join(target.helper_name("wiki")), b"helper").unwrap();
    std::fs::write(dir.join("shale-source-wiki.toml"), manifest).unwrap();
    for (name, text) in files {
        let file = dir.join(Path::new(name));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let installer = BundledInstaller::new(Kind::MacBundle, dir.to_path_buf(), "0.1.0", target);
    Rig { dir, installer }
}

fn on(vault: &mut VaultSettings, enabled: bool) {
    settings::write(vault, "wiki", "push", &SinkSettings { enabled, ..SinkSettings::default() });
}

fn keys() -> Vec<String> {
    let mut k: Vec<String> = Addons.offered().into_iter().map(|o| o.key).collect();
    k.sort();
    k
}

fn enabled() -> Vec<String> {
    vec!["wiki".to_string()]
}

// spec: EXT-127
#[test]
fn ext_127_a_shipped_add_on_lists_its_templates_with_the_key_addon_slash_id_and_a_bad_entry_is_refused_and_the_others_stay() {
    let rig = rig("list", MANIFEST, &[]);
    let mut vault = VaultSettings::default();
    on(&mut vault, true);
    refresh(&rig.installer, &enabled(), &vault);
    assert_eq!(keys(), ["wiki/free", "wiki/simple"]);
    let offered = Addons.offered();
    let simple = offered.iter().find(|o| o.key == "wiki/simple").unwrap();
    assert_eq!((simple.name.as_str(), simple.group.as_str()), ("Simple page", "Wiki"));
    assert!(Addons.text("wiki/simple").unwrap().contains("wiki-layout: simple"));
    // the entry whose file climbs out of the package is named in the problem list, and the others stay
    let problems = Addons.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].reason.contains("\"bad\"") && problems[0].reason.contains("templates.file"), "{problems:?}");
}

// spec: EXT-127, EXT-131
#[test]
fn ext_131_a_text_is_read_from_the_package_once_and_kept() {
    let manifest = "id = \"wiki\"\nversion = \"0.1.0\"\n[protocol]\nmin = \"1.0\"\nmax = \"1.1\"\n[[templates]]\nid = \"a\"\nname = \"A\"\ngroup = \"Wiki\"\nfile = \"templates/a.md\"\n[[templates]]\nid = \"b\"\nname = \"B\"\ngroup = \"Wiki\"\nfile = \"templates/b.md\"\n";
    let rig = rig("read-once", manifest, &[("templates/a.md", "---\ntemplate:\n  kind: new-note\n---\nA\n")]);
    refresh(&rig.installer, &enabled(), &VaultSettings::default());
    assert_eq!(keys(), ["wiki/a"], "b has no file");
    assert!(Addons.problems()[0].id == "wiki/b", "{:?}", Addons.problems());
    // the file goes: the cached text is what the engine gets, no file is read while the app runs
    std::fs::remove_file(rig.dir.join("templates/a.md")).unwrap();
    refresh(&rig.installer, &enabled(), &VaultSettings::default());
    assert_eq!(Addons.text("wiki/a").unwrap(), "---\ntemplate:\n  kind: new-note\n---\nA\n");
    // switched off, the cache is dropped: switched on again the text is read again, and the file is gone
    refresh(&rig.installer, &[], &VaultSettings::default());
    assert!(keys().is_empty());
    refresh(&rig.installer, &enabled(), &VaultSettings::default());
    assert!(keys().is_empty(), "read again, and the file is not there");
}

// spec: EXT-127, TPL-063
#[test]
fn ext_127_a_text_over_256_kb_or_with_a_nul_or_a_front_matter_that_does_not_parse_is_refused() {
    let big = "x".repeat(256 * 1024 + 1);
    let mut manifest = "id = \"wiki\"\nversion = \"0.1.0\"\n[protocol]\nmin = \"1.0\"\nmax = \"1.1\"\n".to_string();
    // (the text of `nul` is in the manifest, the text of `big` in a file: a manifest is read with a limit of its own)
    for (id, text) in [("big", ""), ("nul", "text = \"a\\u0000b\"\n"), ("ok", "text = \"fine\\n\"\n")] {
        manifest.push_str(&format!("[[templates]]\nid = \"{id}\"\nname = \"N\"\ngroup = \"G\"\nfile = \"templates/{id}.md\"\n{text}"));
    }
    let rig = rig("limits", &manifest, &[("templates/big.md", &big)]);
    refresh(&rig.installer, &enabled(), &VaultSettings::default());
    assert_eq!(keys(), ["wiki/ok"]);
    assert_eq!(Addons.problems().len(), 2, "{:?}", Addons.problems());
}

// spec: EXT-128, TPL-021
#[test]
fn ext_128_a_template_is_offered_while_its_add_on_is_on_and_gone_when_it_is_off() {
    let rig = rig("on-off", MANIFEST, &[]);
    let mut vault = VaultSettings::default();
    on(&mut vault, true);
    refresh(&rig.installer, &enabled(), &vault);
    assert_eq!(keys().len(), 2);
    let before = tpl::shipped_generation();
    refresh(&rig.installer, &enabled(), &vault);
    assert_eq!(tpl::shipped_generation(), before, "nothing changed: the menus' cache stays");
    refresh(&rig.installer, &[], &vault);
    assert!(keys().is_empty() && entries().is_empty() && Addons.hints().is_empty());
    assert_ne!(tpl::shipped_generation(), before);
}

// spec: EXT-153, TPL-065, TPL-066
#[test]
fn tpl_065_a_template_that_needs_a_sink_is_offered_only_while_the_sink_is_on_and_a_hint_shows_while_it_is_off() {
    let rig = rig("sink", MANIFEST, &[]);
    let root = test_dir::TestDir::new("addon-templates-sink-vault");
    let mut vault = VaultSettings::default();
    // the sink has no settings at all: off
    refresh(&rig.installer, &enabled(), &vault);
    assert_eq!(keys(), ["wiki/free"], "the template that needs no sink stays");
    assert!(Addons.text("wiki/simple").is_none(), "it cannot be made while the sink is off");
    let hints = Addons.hints();
    assert_eq!(hints.len(), 1);
    assert_eq!(hints[0].text, "Wiki templates: set up Wiki…");
    // the engine's list carries the hint and not the template
    let list = tpl::List::build(root.path(), &tpl::shipped());
    assert!(list.hints.iter().any(|h| h.text == "Wiki templates: set up Wiki…"));
    assert!(list.entries.iter().all(|e| e.id != "wiki/simple") && list.entries.iter().any(|e| e.id == "wiki/free"));
    // switched on in the vault's settings: offered, no hint
    on(&mut vault, true);
    refresh(&rig.installer, &enabled(), &vault);
    assert_eq!(keys(), ["wiki/free", "wiki/simple"]);
    assert!(Addons.hints().is_empty());
    let list = tpl::List::build(root.path(), &tpl::shipped());
    assert!(list.hints.is_empty() && list.entries.iter().any(|e| e.id == "wiki/simple"));
    // switched off again, or never switched on for the sink named: the hint is back
    on(&mut vault, false);
    refresh(&rig.installer, &enabled(), &vault);
    assert_eq!(keys(), ["wiki/free"]);
    assert_eq!(Addons.hints().len(), 1);
    // the add-on off: no hint either, it is not the add-on's to show
    refresh(&rig.installer, &[], &vault);
    assert!(Addons.hints().is_empty());
}

// spec: TPL-062, EXT-153, TPL-065
#[test]
fn tpl_062_a_note_made_from_a_template_has_no_publish_or_sink_property_and_the_front_keys_go_only_while_the_sink_is_off() {
    let rig = rig("front", MANIFEST, &[]);
    let dir = test_dir::TestDir::new("addon-templates-front-vault");
    let mut vault = VaultSettings::default();
    let ctx = |off: Vec<String>| Context { title: "Plan".into(), off_keys: off, sink_keys: vec!["wiki".into()], ..Context::new(Stamp::now()) };
    // the sink is on: the note has the layout, but not `publish` and not the sink's property
    on(&mut vault, true);
    refresh(&rig.installer, &enabled(), &vault);
    let t = tpl::resolve(dir.path(), &tpl::shipped(), "wiki/simple").unwrap();
    assert_eq!(dropped_keys("wiki/simple"), Vec::<String>::new());
    let made = tpl::expand_for_test(&t, Mode::NewNote, &[], &ctx(dropped_keys("wiki/simple")));
    assert_eq!(made.text, "---\nwiki-layout: simple\ntitle: Plan\n---\nBody\n");
    // the sink is off: the template cannot be made, but a copy of the person that is in the vault can, and it loses the front key too
    on(&mut vault, false);
    refresh(&rig.installer, &enabled(), &vault);
    assert!(tpl::resolve(dir.path(), &tpl::shipped(), "wiki/simple").is_err(), "not offered");
    assert_eq!(dropped_keys("wiki/simple"), ["wiki-layout"]);
    let off = tpl::expand_for_test(&t, Mode::NewNote, &[], &ctx(dropped_keys("wiki/simple")));
    assert_eq!(off.text, "---\ntitle: Plan\n---\nBody\n", "only the front key is more: `title` stays");
    assert!(dropped_keys("wiki/free").is_empty() && dropped_keys("else/where").is_empty());
}

// spec: EXT-131
#[test]
fn ext_131_a_frame_with_nothing_changed_lists_and_reads_nothing() {
    let rig = rig("frames", MANIFEST, &[]);
    let mut vault = VaultSettings::default();
    on(&mut vault, true);
    let before = work();
    for _ in 0..200 {
        refresh(&rig.installer, &enabled(), &vault);
    }
    assert_eq!(work() - before, 1, "only the first frame did the work");
    // a change of the add-ons that are on, or of the vault's sinks, does it again
    refresh(&rig.installer, &[], &vault);
    on(&mut vault, false);
    refresh(&rig.installer, &enabled(), &vault);
    assert_eq!(work() - before, 3);
}
