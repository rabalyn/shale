//! The starter notes of the "New document…" wizard without a window (TEX-072 to TEX-074).

use super::fit::{fit, Fit};
use super::newdoc::*;
use super::sets::{self, KindManifest, SetSettings};
use super::sets_tests::{make_set, META};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn kind(mapping: &str, fields: &str) -> KindManifest {
    KindManifest::parse(&format!("name = \"Thesis\"\ndescription = \"A thesis\"\nmapping = \"{mapping}\"\nclass = \"scrbook\"\n{fields}")).unwrap()
}

const FIELDS: &str = "[[fields]]\nkey = \"title\"\nlabel = \"Title of the work\"\ncommand = \"title\"\nrequired = true\n\
[[fields]]\nkey = \"author\"\nlabel = \"Author\"\ncommand = \"author\"\nrequired = true\n\
[[fields]]\nkey = \"type\"\nlabel = \"Type\"\ncommand = \"type\"\nchoices = [\"Bachelor thesis\", \"Master thesis\"]\n\
[[fields]]\nkey = \"month\"\nlabel = \"Month\"\ncommand = \"month\"\ndefault = \"June\"\nchoices = [\"May\", \"June\"]\n\
[[fields]]\nkey = \"note\"\nlabel = \"Note: for the board\"\ncommand = \"note\"\n";

fn vault(tag: &str) -> test_dir::TestDir {
    test_dir::TestDir::new(&format!("newdoc-{tag}"))
}

// spec: TEX-072
#[test]
fn tex_072_a_generated_starter_has_the_template_and_every_field_with_its_label_or_its_choice() {
    let k = kind("book", FIELDS);
    let text = generate("hs", "thesis", &k, &SetSettings::default(), &BTreeMap::new());
    let front: Vec<&str> = text.lines().skip(1).take_while(|l| *l != "---").collect();
    assert_eq!(
        front,
        ["latex-template: hs/thesis", "title: <Title of the work>", "author: <Author>", "type: Bachelor thesis", "month: June", "note: \"<Note: for the board>\""],
        "every field: the label in angle brackets, the first choice (the default when it is one), a value that YAML would misread quoted"
    );
    // the person's pick, and a pick that is no choice (ignored)
    let picks = BTreeMap::from([("type".to_string(), "Master thesis".to_string()), ("month".to_string(), "April".to_string())]);
    let text = generate("hs", "thesis", &k, &SetSettings::default(), &picks);
    assert!(text.contains("type: Master thesis\n") && text.contains("month: June\n"), "{text}");
    // the author of the set's settings fills the author
    let settings = SetSettings { author: "Ada Lovelace".into(), ..SetSettings::default() };
    assert!(generate("hs", "thesis", &k, &settings, &BTreeMap::new()).contains("author: Ada Lovelace\n"));
    // the front matter reads back through the properties of a note
    let props = crate::markdown::front_matter_values(&text);
    assert_eq!(super::dialog::note_choice(&props), Some(("hs".into(), "thesis".into())));
}

// spec: TEX-072
#[test]
fn tex_072_a_value_is_quoted_when_yaml_would_read_it_as_something_else() {
    let k = kind("article", "[[fields]]\nkey = \"a\"\nlabel = \"x\"\nchoices = [\"\", \"- dash\", \"\\\"hi\\\" there\", \"\\\"back\\\\slash\", \"tail: \", \"plain\"]\n");
    let with = |pick: &str| generate("s", "k", &k, &SetSettings::default(), &BTreeMap::from([("a".to_string(), pick.to_string())]));
    assert!(with("").contains("a: \"\"\n"));
    assert!(with("- dash").contains("a: \"- dash\"\n"));
    assert!(with("\"hi\" there").contains("a: \"\\\"hi\\\" there\"\n"));
    assert!(with("\"back\\slash").contains("a: \"\\\"back\\\\slash\"\n"));
    assert!(with("tail: ").contains("a: \"tail: \"\n"));
    assert!(with("plain").contains("a: plain\n"));
}

// spec: TEX-073
#[test]
fn tex_073_the_skeleton_has_the_headings_the_mapping_expects_and_the_note_is_made_for_its_kind() {
    let settings = SetSettings::default();
    for (mapping, headings) in [("article", "## Introduction"), ("book", "# Introduction"), ("beamer", "## Outline"), ("poster", "## Aim"), ("letter", "Write the letter here.")] {
        let k = kind(mapping, FIELDS);
        let text = generate("hs", "thesis", &k, &settings, &BTreeMap::new());
        assert!(text.contains(&format!("---\n{headings}")), "{mapping}: {text}");
        // its placeholders are no values (TEX-090): filled in, it is made for its kind
        assert_eq!(fit(&text, "hs", "thesis", &k, &settings), Fit::Missing("title, author".into()), "{mapping}: a placeholder is missing");
        let text = text.replace("<Title of the work>", "A Title").replace("<Author>", "Ada");
        assert_eq!(fit(&text, "hs", "thesis", &k, &settings), Fit::MadeFor, "{mapping}: the starter is made for its kind");
        // and for no other kind of another set
        assert_eq!(fit(&text, "other", "thesis", &k, &settings), Fit::MadeForOther("hs/thesis".into()));
    }
    // a book has no section where chapters belong: no `##` before the first `#`
    let book = generate("hs", "thesis", &kind("book", FIELDS), &settings, &BTreeMap::new());
    assert!(!book.contains("\n## "), "{book}");
}

// spec: TEX-074
#[test]
fn tex_074_a_set_may_ship_its_own_starter_with_the_files_next_to_it() {
    let v = vault("hand");
    let dir = make_set(&v, "hs", META, &[("thesis", "name = \"Thesis\"\nmapping = \"book\"\nclass = \"my\"\n"), ("slides", "name = \"Slides\"\nmapping = \"beamer\"\nclass = \"my\"\n")]);
    std::fs::create_dir_all(dir.join("starters")).unwrap();
    std::fs::write(dir.join("starters/thesis.md"), "---\nlatex-template: hs/thesis\n---\n# Mine\n").unwrap();
    std::fs::write(dir.join("starters/refs.bib"), "@book{a}").unwrap();
    std::fs::write(dir.join("starters/figure.png"), [0u8, 159, 255]).unwrap();
    let set = sets::scan(&v).into_iter().find_map(|e| e.info.ok()).unwrap();
    let mine = &set.kinds.iter().find(|(id, _)| id == "thesis").unwrap().1;
    let got = starter(&set, "thesis", mine, &BTreeMap::new());
    assert!(got.hand_written);
    assert_eq!(got.text, "---\nlatex-template: hs/thesis\n---\n# Mine\n");
    assert_eq!(got.files, vec![("figure.png".to_string(), vec![0u8, 159, 255]), ("refs.bib".to_string(), b"@book{a}".to_vec())], "every file but the notes, by name");
    // a kind without a hand-written note is made from the manifest, and has no files
    let slides = &set.kinds.iter().find(|(id, _)| id == "slides").unwrap().1;
    let made = starter(&set, "slides", slides, &BTreeMap::new());
    assert!(!made.hand_written && made.files.is_empty() && made.text.starts_with("---\nlatex-template: hs/slides\n"));
    assert!(hand_written(&dir, "slides").is_none());
    assert!(starter_files(&v.join("none")).is_empty());
}

// spec: TEX-071
#[test]
fn tex_071_the_wizard_lists_the_kinds_of_the_sets_that_have_some_and_starts_on_the_first() {
    let v = vault("wizard");
    make_set(&v, "b", META, &[("one", "name = \"One\"\nmapping = \"article\"\nclass = \"my\"\n[[fields]]\nkey = \"type\"\nchoices = [\"X\", \"Y\"]\n"), ("two", "name = \"Two\"\nmapping = \"book\"\nclass = \"my\"\n")]);
    make_set(&v, "a", META, &[("solo", "name = \"Solo\"\nmapping = \"letter\"\nclass = \"my\"\n")]);
    std::fs::create_dir_all(sets::sets_root(&v).join("empty")).unwrap();
    let mut w = Wizard::new(&v, PathBuf::from("Notes"));
    assert_eq!(w.sets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["a", "b"], "the sets with kinds, by name");
    assert_eq!((w.set, w.kind.as_str(), w.folder.as_path()), (0, "solo", std::path::Path::new("Notes")));
    w.choose(1, "one");
    assert_eq!((w.set, w.kind.as_str()), (1, "one"));
    assert_eq!(w.picks, BTreeMap::from([("type".to_string(), "X".to_string())]), "a field with choices starts on its first");
    w.picks.insert("type".into(), "Y".into());
    assert!(w.starter().unwrap().text.contains("type: Y\n"));
    w.choose(1, "two");
    assert!(w.picks.is_empty(), "the choices of another kind are gone");
    w.choose(0, "nosuch");
    w.choose(9, "one");
    assert_eq!((w.set, w.kind.as_str()), (1, "two"), "a kind that is not there changes nothing");
    assert!(!w.has_hand_written());
    // a vault without sets: nothing chosen, no starter
    let none = Wizard::new(&v.join("nowhere"), PathBuf::new());
    assert!(none.sets.is_empty() && none.current_kind().is_none() && none.starter().is_none() && !none.has_hand_written());
}

// spec: TEX-090
#[test]
fn tex_090_the_placeholder_of_a_list_field_has_no_separator_in_it_so_the_split_into_lines_keeps_it_whole() {
    let k = kind("book", "[[fields]]\nkey = \"reviewer\"\nlabel = \"Reviewers (separated by \\\\and)\"\ncommand = \"reviewer\"\n[[fields]]\nkey = \"department\"\nlabel = \"Department (a short name such as ce, or the full name)\"\ncommand = \"department\"\n[[fields]]\nkey = \"address\"\nlabel = \"Address (one line, then \\\\\\\\)\"\nkomavar = \"fromaddress\"\n");
    assert_eq!(k.fields[0].label, "Reviewers (separated by \\and)");
    let text = generate("tuda", "thesis", &k, &SetSettings::default(), &BTreeMap::new());
    assert!(text.contains("reviewer: <Reviewers>\n"), "{text}");
    assert!(text.contains("department: <Department (a short name such as ce, or the full name)>\n"), "a hint without a separator stays: {text}");
    assert!(text.contains("address: <Address>\n"), "the line separator of an address too: {text}");
    // the value reaches the writer as one value, and is a placeholder
    let props = crate::markdown::front_matter_values(&text);
    let reviewer = &props.iter().find(|(k, _)| k == "reviewer").unwrap().1;
    assert_eq!(reviewer, &["<Reviewers>".to_string()]);
    assert!(super::fit::is_placeholder(&reviewer[0]));
}
