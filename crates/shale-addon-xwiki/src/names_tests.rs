//! XWIKI-021, XWIKI-022: the nested pages of the folders and their clean names.

use super::names::{attachment_name, encode, is_folder_note, is_inside, page_name, pages, view_url, PageRef};

fn keys(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

// spec: XWIKI-021
#[test]
fn xwiki_021_folders_are_nested_pages_and_a_folder_note_is_the_page_of_its_folder() {
    let notes = keys(&["Guide.md", "Printers/Printers.md", "Printers/Setup.md", "Printers/Old/Notes.md", "index.md", "Net/index.md"]);
    let (refs, _) = pages(&notes, &["Docs".to_string()], "");
    let r = |s: &str| refs[s].reference();
    assert_eq!(r("Guide.md"), "Docs.Guide.WebHome");
    assert_eq!(r("Printers/Printers.md"), "Docs.Printers.WebHome", "named like its folder");
    assert_eq!(r("Printers/Setup.md"), "Docs.Printers.Setup.WebHome");
    assert_eq!(r("Printers/Old/Notes.md"), "Docs.Printers.Old.Notes.WebHome");
    assert_eq!(r("index.md"), "Docs.WebHome", "the space's own page");
    assert_eq!(r("Net/index.md"), "Docs.Net.WebHome");
    assert!(is_folder_note("a/A.md") && is_folder_note("a/index.md") && !is_folder_note("a/b.md"));
    // the REST path of a page: a space in a space, every name encoded
    assert_eq!(refs["Printers/Old/Notes.md"].rest_path(), "/spaces/Docs/spaces/Printers/spaces/Old/spaces/Notes/pages/WebHome");
    assert_eq!(PageRef(vec!["A B".into(), "ü".into()]).rest_path(), "/spaces/A%20B/spaces/%C3%BC/pages/WebHome");
}

// spec: XWIKI-053
#[test]
fn xwiki_053_the_folders_from_the_home_folder_on_are_the_nested_pages() {
    let notes = keys(&["Work/Wiki/Guide.md", "Work/Wiki/Infra/Net.md", "Work/Wiki/index.md"]);
    let target = ["Main".to_string(), "Team X".to_string()];
    let (refs, _) = pages(&notes, &target, "Work/Wiki");
    assert_eq!(refs["Work/Wiki/Guide.md"].reference(), "Main.Team X.Guide.WebHome");
    assert_eq!(refs["Work/Wiki/Infra/Net.md"].reference(), "Main.Team X.Infra.Net.WebHome");
    assert_eq!(refs["Work/Wiki/index.md"].reference(), "Main.Team X.WebHome", "the index of the home folder is the target's own page");
    assert!(is_inside("Work/Wiki/Guide.md", "Work/Wiki") && !is_inside("Work/Other/Guide.md", "Work/Wiki") && !is_inside("Work/WikiX/a.md", "Work/Wiki") && is_inside("a.md", ""));
}

// spec: XWIKI-022
#[test]
fn xwiki_022_names_hold_no_character_of_a_reference_and_names_that_come_out_the_same_get_a_hash() {
    assert_eq!(page_name("a.b:c\\d/e@f^g"), "a_b_c_d_e_f_g");
    assert_eq!(page_name("100% ok? #1"), "100_ ok_ _1");
    assert_eq!(page_name("  "), "_");
    assert_eq!(page_name(&"x".repeat(400)).chars().count(), 250);
    assert_eq!(page_name("Zeichen äöü ß"), "Zeichen äöü ß");
    // `a.b` and `a_b` come out the same, and so do names that differ only in case
    let notes = keys(&["a.b.md", "a_b.md", "Same.md", "same.md"]);
    let (refs, changed) = pages(&notes, &["S".to_string()], "");
    let all: Vec<String> = notes.iter().map(|n| refs[n].reference().to_lowercase()).collect();
    let mut unique = all.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 4, "{all:?}");
    assert!(changed.contains(&"a.b.md".to_string()), "{changed:?}");
    // the same input makes the same pages again
    assert_eq!(pages(&notes, &["S".to_string()], "").0, refs);
    // a reference never holds a dot but the one before WebHome
    for r in refs.values() {
        assert!(r.0.iter().all(|s| !s.contains('.')), "{r:?}");
    }
    assert_eq!(attachment_name("../a/b c#1.png"), "b c_1.png");
    assert_eq!(attachment_name(".."), "_");
    assert_eq!(encode("a b/ü"), "a%20b%2F%C3%BC");
}

// spec: XWIKI-106
#[test]
fn xwiki_106_the_view_address_of_a_page_is_built_from_the_server_the_wiki_and_the_names() {
    let page = PageRef(vec!["Main".into(), "Team X".into(), "Note".into()]);
    assert_eq!(view_url("https://wiki.example.org/", "xwiki", &page), "https://wiki.example.org/bin/view/Main/Team%20X/Note/");
    assert_eq!(view_url("https://wiki.example.org", "", &page), "https://wiki.example.org/bin/view/Main/Team%20X/Note/");
    assert_eq!(view_url("https://wiki.example.org", "docs", &page), "https://wiki.example.org/wiki/docs/view/Main/Team%20X/Note/");
}
