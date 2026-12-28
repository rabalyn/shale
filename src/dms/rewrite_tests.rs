//! The tests of the rewrite of Paperless links after a server move (DMS-060, DMS-061). The dialog and the writing of the notes
//! are tested in the window (`app/dms_links_tests.rs`).

use super::*;
use crate::dms::settings::PaperlessVault;

/// The server moved from `paperless.lan` (an alias now) to `paperless.example`.
fn recogniser() -> Recogniser {
    Recogniser::of(&PaperlessVault { url: "https://paperless.example".into(), aliases: vec!["https://paperless.lan".into(), "http://10.0.0.5:8000/p".into()], ..PaperlessVault::default() }).unwrap()
}

// spec: DMS-060
#[test]
fn dms_060_the_links_of_an_alias_move_to_the_base_address_and_the_rest_of_the_address_stays() {
    let rec = recogniser();
    let text = "See [Rechnung](https://paperless.lan/documents/7/details) and [Brief](<http://10.0.0.5:8000/p/documents/8>) and https://paperless.lan/documents/9/details?page=2 here.\nAnd [https://paperless.lan/documents/7/details](https://paperless.lan/documents/7/details), [new](https://paperless.example/documents/1/details).\n";
    let (out, n) = rewrite(text, &rec).unwrap();
    assert_eq!(n, 4, "four links: the label that repeats the address is not another one");
    assert_eq!(
        out,
        "See [Rechnung](https://paperless.example/documents/7/details) and [Brief](<https://paperless.example/documents/8>) and https://paperless.example/documents/9/details?page=2 here.\nAnd [https://paperless.example/documents/7/details](https://paperless.example/documents/7/details), [new](https://paperless.example/documents/1/details).\n"
    );
    assert_eq!(rewrite(&out, &rec), None, "nothing is left to change");
}

// spec: DMS-060
#[test]
fn dms_060_nothing_inside_code_spans_or_fenced_blocks_changes() {
    let rec = recogniser();
    let text = "`https://paperless.lan/documents/1/details` and [a](https://paperless.lan/documents/2/details)\n\n```\n[b](https://paperless.lan/documents/3/details)\nhttps://paperless.lan/documents/4/details\n```\n\n    plain https://paperless.lan/documents/5/details\n";
    let (out, n) = rewrite(text, &rec).unwrap();
    assert_eq!(n, 2, "the link of the line and the bare address in the indented text; the code span and the fence stay");
    assert!(out.contains("`https://paperless.lan/documents/1/details`"), "{out}");
    assert!(out.contains("[b](https://paperless.lan/documents/3/details)\nhttps://paperless.lan/documents/4/details\n"), "{out}");
    assert!(out.contains("[a](https://paperless.example/documents/2/details)"), "{out}");
}

// spec: DMS-061
#[test]
fn dms_061_an_address_that_is_neither_the_base_nor_an_alias_is_not_touched() {
    let rec = recogniser();
    let text = "[x](https://other.example/documents/1/details) [y](https://paperless.lan.evil.test/documents/2/details) [z](https://paperless.lan@evil.test/documents/3/details) [w](https://paperless.lan/files/4) [v](https://paperless.example/documents/5/details)\n";
    assert_eq!(rewrite(text, &rec), None, "other servers, look-alikes, other pages of the server and links that are on the base already");
}

// spec: EDIT-476, DMS-061
#[test]
fn edit_476_an_address_in_angle_brackets_is_rewritten_and_keeps_its_brackets() {
    let rec = recogniser();
    assert_eq!(rewrite("see <https://paperless.lan/documents/1/details> now\n", &rec), Some(("see <https://paperless.example/documents/1/details> now\n".to_string(), 1)));
}

// spec: DMS-060
#[test]
fn dms_060_the_plan_lists_the_notes_with_links_to_change_in_path_order_with_their_first_examples() {
    let rec = recogniser();
    let notes: Vec<(PathBuf, String)> = vec![
        (PathBuf::from("b/Two.md"), "[a](https://paperless.lan/documents/2/details)\n".into()),
        (PathBuf::from("Plain.md"), "Nothing here, and [x](https://example.org/a).\n".into()),
        (PathBuf::from("a/One.md"), "[a](https://paperless.lan/documents/1/details) [b](https://paperless.lan/documents/3/details) [c](https://paperless.lan/documents/4/details) [d](https://paperless.lan/documents/5/details) [e](https://paperless.lan/documents/6/details) [f](https://paperless.lan/documents/7/details)\n".into()),
    ];
    let items = plan(notes.iter().map(|(p, t)| (p, t.as_str())), &rec);
    assert_eq!(items.iter().map(|i| (i.rel.as_path().to_string_lossy().replace('\\', "/"), i.links)).collect::<Vec<_>>(), [("a/One.md".to_string(), 6), ("b/Two.md".to_string(), 1)]);
    assert_eq!(items[0].examples.len(), MAX_EXAMPLES, "the first few changes are shown, not all of them");
    assert_eq!(items[0].examples[0], ("https://paperless.lan/documents/1/details".to_string(), "https://paperless.example/documents/1/details".to_string()));
    assert_eq!(items[0].text, notes[2].1, "the text the plan was made from");
}
