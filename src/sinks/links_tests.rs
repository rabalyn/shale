//! XWIKI-180, XWIKI-182: the links the core finds for the window before a push, and the one function that marks a note.

use super::links::{marked, Finder, Standing};
use super::settings::SinkSettings;
use crate::vault::Vault;
use crate::vault_state::VaultSettings;
use serde_json::json;
use shale_source_protocol::SinkDecl;
use test_dir::TestDir;

fn decl() -> SinkDecl {
    serde_json::from_value(json!({"id": "push", "name": "Test", "push_label": "Push", "reads": ["notes"], "note_property": "xwiki", "home_keys": "home",
        "settings_schema": {"type": "object", "properties": {"home": {"type": "string"}}}}))
    .unwrap()
}

fn sink(home: &str, f: impl FnOnce(&mut SinkSettings)) -> SinkSettings {
    let mut s = SinkSettings { enabled: true, ..SinkSettings::default() };
    s.values.insert("home".into(), json!(home));
    f(&mut s);
    s
}

fn vault_of(dir: &TestDir, files: &[(&str, &str)]) -> Vault {
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    Vault::open(dir).unwrap()
}

// spec: XWIKI-180
#[test]
fn xwiki_180_linked_and_embedded_notes_are_sorted_into_published_unmarked_and_cannot_with_the_reason() {
    let dir = TestDir::new("links-sorted");
    let vault = vault_of(
        &dir,
        &[
            ("Docs/A.md", "---\nxwiki: true\n---\n[[Docs/Open]] ![[Docs/Embed]] [[Docs/No]] [[Docs/Held]] [[Elsewhere/Out]] [[Docs/Mail]] [[Docs/A]] [[Docs/Open]] [[Docs/Excluded]]\n"),
            ("Docs/Open.md", "---\nxwiki: true\n---\nO\n"),
            ("Docs/Embed.md", "E\n"),
            ("Docs/No.md", "---\nxwiki: false\n---\nN\n"),
            ("Docs/Held.md", "H\n"),
            ("Docs/Excluded.md", "X\n"),
            ("Docs/Mail.md", "---\ntype: email\n---\nM\n"),
            ("Elsewhere/Out.md", "Out\n"),
        ],
    );
    let s = sink("Docs", |s| s.rules.exclude_notes = vec!["Docs/Excluded.md".into()]);
    let finder = Finder::new(&vault, &VaultSettings::default(), &s, &decl()).unwrap();
    let got: Vec<(String, Standing, bool)> = finder.links_of(&vault, "Docs/A.md").into_iter().map(|l| (l.key, l.standing, l.private)).collect();
    let keys: Vec<&str> = got.iter().map(|g| g.0.as_str()).collect();
    assert_eq!(keys, ["Docs/Open.md", "Docs/Embed.md", "Docs/No.md", "Docs/Held.md", "Elsewhere/Out.md", "Docs/Mail.md", "Docs/Excluded.md"], "each once, never the note itself");
    assert_eq!(got[0].1, Standing::Published);
    assert_eq!(got[1].1, Standing::Unmarked, "an embed counts like a link; no rule chooses it and nothing forbids it");
    assert!(matches!(&got[2].1, Standing::Cannot(why) if why.contains("xwiki: false")));
    assert_eq!(got[3].1, Standing::Unmarked);
    assert!(matches!(&got[4].1, Standing::Cannot(why) if why.contains("outside every home folder")));
    assert_eq!(got[5].1, Standing::Unmarked, "a private note can be marked");
    assert!(got[5].2, "and is labelled private");
    assert!(matches!(&got[6].1, Standing::Cannot(why) if why.contains("excluded")));
    assert!(finder.links_of(&vault, "Nothing.md").is_empty());
}

// spec: XWIKI-180, EXT-159
#[test]
fn xwiki_180_a_link_in_a_private_comment_or_a_version_of_the_person_is_none_and_a_note_the_gate_refuses_has_no_links() {
    let dir = TestDir::new("links-gated");
    let vault = vault_of(
        &dir,
        &[
            ("Docs/A.md", "---\nxwiki: true\n---\n[[Docs/Shown]] %%[[Docs/Hidden]]%% <!-- [[Docs/Hidden2]] -->\n\n<!-- shale: mine -->\n[[Docs/Own]]\n<!-- /shale: mine -->\n"),
            ("Docs/Bad.md", "---\nxwiki: true\n---\n[[Docs/Shown]] %% never closed\n"),
            ("Docs/Shown.md", "S\n"),
            ("Docs/Hidden.md", "H\n"),
            ("Docs/Hidden2.md", "H2\n"),
            ("Docs/Own.md", "O\n"),
        ],
    );
    let blocks: SinkDecl = serde_json::from_value(json!({"id": "push", "name": "Test", "push_label": "Push", "reads": ["notes"], "note_property": "xwiki", "home_keys": "home", "note_form": "blocks",
        "settings_schema": {"type": "object", "properties": {"home": {"type": "string"}}}}))
    .unwrap();
    for (form, decl) in [("markdown", decl()), ("blocks", blocks)] {
        let finder = Finder::new(&vault, &VaultSettings::default(), &sink("Docs", |_| {}), &decl).unwrap();
        // the break: let `links_of` read `note.resolved` again in place of `choose::targets_gated`: the three hidden links are offered
        let keys: Vec<String> = finder.links_of(&vault, "Docs/A.md").into_iter().map(|l| l.key).collect();
        assert_eq!(keys, ["Docs/Shown.md"], "{form}: only the link a sink would be sent");
        assert!(finder.links_of(&vault, "Docs/Bad.md").is_empty(), "{form}: a note that is not sent has no links");
        let warned = finder.plain_text_warnings(&vault, &["Docs/A.md".to_string()]);
        assert!(warned.iter().all(|w| !w.contains("Hidden") && !w.contains("Own")), "{form}: {warned:?}");
    }
}

// spec: XWIKI-180
#[test]
fn xwiki_180_a_sink_that_takes_every_note_or_has_no_property_has_no_finder() {
    let dir = TestDir::new("links-none");
    let vault = vault_of(&dir, &[("A.md", "a\n")]);
    let all: SinkDecl = serde_json::from_value(json!({"id": "push", "name": "T", "push_label": "P", "choose": "all", "note_property": "xwiki"})).unwrap();
    assert!(Finder::new(&vault, &VaultSettings::default(), &sink("", |_| {}), &all).is_none());
    let none: SinkDecl = serde_json::from_value(json!({"id": "push", "name": "T", "push_label": "P"})).unwrap();
    assert!(Finder::new(&vault, &VaultSettings::default(), &sink("", |_| {}), &none).is_none());
}

// spec: XWIKI-182
#[test]
fn xwiki_182_the_marked_text_is_what_the_property_function_makes_and_marking_twice_changes_nothing() {
    let once = marked("# Title\n\nbody\n", "xwiki");
    assert!(once.starts_with("---\nxwiki: true\n---\n"), "{once:?}");
    assert!(once.ends_with("# Title\n\nbody\n"));
    assert_eq!(marked(&once, "xwiki"), once);
    let kept = marked("---\ntags: [a]\n---\ntext\n", "xwiki");
    assert!(kept.contains("tags: [a]") && kept.contains("xwiki: true"));
}

// spec: XWIKI-185
#[test]
fn xwiki_185_the_command_line_lists_the_links_that_would_be_plain_text_and_asks_nobody() {
    let dir = TestDir::new("links-warnings");
    let vault = vault_of(&dir, &[("Docs/A.md", "---\nxwiki: true\n---\n[[Docs/Open]] [[Docs/Held]] [[Docs/No]]\n"), ("Docs/Open.md", "---\nxwiki: true\n---\nO\n"), ("Docs/Held.md", "H\n"), ("Docs/No.md", "---\nxwiki: false\n---\nN\n")]);
    let finder = Finder::new(&vault, &VaultSettings::default(), &sink("Docs", |_| {}), &decl()).unwrap();
    let roots = vec!["Docs/A.md".to_string()];
    let warnings = finder.plain_text_warnings(&vault, &roots);
    assert_eq!(warnings.len(), 2, "{warnings:?}: the link to a published note is a link");
    assert!(warnings[0].contains("Docs/Held.md") && warnings[0].contains("not marked") && warnings[0].contains("plain text"));
    assert!(warnings[1].contains("Docs/No.md") && warnings[1].contains("xwiki: false"));
    // a note that goes along is no plain text link
    let both = vec!["Docs/A.md".to_string(), "Docs/Held.md".to_string()];
    assert_eq!(finder.plain_text_warnings(&vault, &both).len(), 1);
    assert_eq!(finder.chosen_keys(), ["Docs/A.md", "Docs/Open.md"]);
}

// spec: XWIKI-182
#[test]
fn xwiki_182_a_note_is_marked_only_when_the_made_text_is_the_note_plus_the_mark_and_in_no_other_case() {
    use super::links::mark_check;
    let ok = |t: &str| mark_check(t, "xwiki").unwrap_or_else(|e| panic!("{t:?}: {e}"));
    assert!(ok("# A\n").starts_with("---\nxwiki: true\n---\n") && ok("# A\n").ends_with("# A\n"));
    assert!(ok("---\ntags: [a]\n---\ntext\n").contains("tags: [a]"));
    assert_eq!(ok("---\nxwiki: true\n---\nt\n"), "---\nxwiki: true\n---\nt\n", "marked already: no change");
    assert!(ok("---\nxwiki: false\n---\nt\n").contains("xwiki: true"), "false is a value that can be changed by a person who ticks it (the finder says such a note cannot be ticked)");
    for (text, why) in [
        ("\u{feff}# A\n", "byte-order"),
        ("---\nxwiki: true\n# never closed\n", "not closed"),
        ("---\nxwiki: true\nxwiki: false\n---\nt\n", "twice"),
        ("---\nXWiki: false\n---\nt\n", "not written as"),
        ("---\nxwiki: maybe\n---\nt\n", "not written as"),
        ("---\nxwiki:\n  - a\n---\nt\n", "not written as"),
    ] {
        let e = mark_check(text, "xwiki").expect_err(text);
        assert!(e.contains(why), "{text:?}: {e}");
    }
    let crlf = mark_check("# A\r\nline\r\n", "xwiki");
    assert!(crlf.as_ref().map_or_else(|e| e.contains("line ends"), |m| m.matches('\n').count() == m.matches("\r\n").count()), "{crlf:?}: a CRLF note is marked with CRLF or not at all");
}
