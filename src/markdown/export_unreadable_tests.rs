//! A note the vault cannot read in an export (#1488): the embed of it, a book, a board. The other exports have their tests where their code is
//! (the window's single exports in `app.rs`, the site, the sinks, the canvas, the Typst and LaTeX books).

use super::export_embeds::expand;
use super::export_prep::{begin, take_comment_notices};
use crate::pdf::book;
use crate::pdf::book_export::export_book_made;
use crate::pdf::export::ExportOptions;
use crate::vault::Vault;
use std::path::Path;

/// A note in UTF-8 with umlauts and one bad byte: the vault cannot read it (`Charset::damaged_utf8`, DATA-008), so its text is empty and it says why.
pub(crate) const DAMAGED: &[u8] = b"# B\xc3\xa4d\n\nGr\xc3\xbc\xc3\x9fe f\xc3\xbcr \xc3\x84nderungen \xff\n\n## Part\n\nSECRETTEXT ^i1\n";

fn vault(tag: &str, files: &[(&str, &[u8])]) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::with_name(&format!("unreadable-{tag}"), "vault");
    for (name, bytes) in files {
        let path = d.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    (Vault::open(&d).unwrap(), d)
}

fn reason(v: &Vault, rel: &str) -> String {
    v.notes[Path::new(rel)].unreadable.clone().unwrap_or_else(|| panic!("{rel} is readable"))
}

// spec: LINK-019, #1488
#[test]
fn link_019_the_embed_of_a_note_that_cannot_be_read_is_words_with_no_path_or_text_and_one_warning_with_the_reason() {
    let host = "# Host\n\n![[Bad]]\n\n![[Bad#Part]]\n\n![[Bad#^i1]]\n\nafter\n";
    let (v, d) = vault("embed", &[("Bad.md", DAMAGED), ("Host.md", host.as_bytes())]);
    begin();
    // (removing the check before `check_comments` in `export_embeds::written` leaves the embeds empty and the warning out)
    let out = expand(&v, Path::new("Host.md"), host, crate::markdown::export_scope::Scope::All);
    assert_eq!(out.matches("*Note “Bad” could not be read*").count(), 3, "{out}");
    assert!(out.contains("after") && !out.contains("![["), "{out}");
    assert!(!out.contains("SECRETTEXT") && !out.contains("nderungen") && !out.contains(&*d.to_string_lossy()), "{out}");
    // (removing the CHECKED guard of `export_prep::unreadable_embed` says it once for each embed)
    let said = take_comment_notices();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("“Bad.md”") && said[0].contains(&reason(&v, "Bad.md")), "{said:?}");
}

// spec: BOOK-001, #1488
#[test]
fn book_001_a_note_that_cannot_be_read_is_left_out_of_a_book_and_the_warnings_name_it_once_with_its_reason() {
    let a: &[u8] = b"# Alpha\n\nalpha text\n";
    let (v, _d) = vault("book", &[("T/a.md", a), ("T/Bad.md", DAMAGED), ("T/P/index.md", DAMAGED), ("T/P/x.md", b"# X\n\nx text\n")]);
    let plan = book::plan(&v, Path::new("T")).unwrap();
    // (removing `|| unreadable(..)` in `Ctx::items` makes an empty chapter of it)
    let lines = plan.lines();
    let bad = lines.iter().find(|l| l.name == "Bad").unwrap();
    assert!(bad.left_out && bad.number.is_none(), "{lines:?}");
    assert!(lines.iter().filter(|l| !l.left_out && !l.part).count() == 2, "{lines:?}");
    // (removing the filter in `Ctx::part` prints the unreadable folder note of the part)
    assert!(plan.items.iter().any(|i| matches!(i, book::Item::Part(p) if p.note.is_none() && p.folder_note.is_some())), "{plan:?}");
    let made = export_book_made(&v, Path::new("T"), &ExportOptions::for_note(), None).unwrap();
    // (removing `plan.unreadable_warnings` in `book_export::lay_out` leaves the book without a word)
    for name in ["T/Bad.md", "T/P/index.md"] {
        let named: Vec<&String> = made.warnings.iter().filter(|w| w.contains(&format!("“{name}”"))).collect();
        assert_eq!(named.len(), 1, "{name}: {:?}", made.warnings);
        assert!(named[0].contains(&reason(&v, name)), "{named:?}");
    }
}

// spec: BOOK-004, #1488
#[test]
fn book_004_a_book_whose_top_note_cannot_be_read_is_an_error_that_names_it_and_not_a_book_without_title() {
    let (v, _d) = vault("book-top", &[("T/index.md", DAMAGED), ("T/a.md", b"# Alpha\n")]);
    // (removing the check in `plan_ordered` makes a book with the folder's name and no options)
    let e = book::plan(&v, Path::new("T")).unwrap_err();
    assert!(e.contains("“T/index.md”") && e.contains(&reason(&v, "T/index.md")), "{e}");
    let e = export_book_made(&v, Path::new("T"), &ExportOptions::for_note(), None).err().expect("no book");
    assert!(e.contains("“T/index.md”"), "{e}");
}

// spec: BOARD-030, #1488
#[test]
fn board_030_a_card_whose_note_cannot_be_read_is_left_out_of_the_pdf_and_named_once() {
    let board: &[u8] = b"---\ntype: board\n---\n# Sprint\n\n## Todo\n\n- [[Alpha]]\n- [[Bad]]\n";
    let (v, _d) = vault("board", &[("Board.md", board), ("Alpha.md", b"# Alpha\n\nalpha text\n"), ("Bad.md", DAMAGED)]);
    // (removing `|| unreadable(..)` in `board::chapter` makes an empty chapter of the card)
    let plan = crate::pdf::board::plan_of(&v, Path::new("Board.md")).unwrap();
    assert!(plan.lines().iter().any(|l| l.name == "Bad" && l.left_out), "{:?}", plan.lines());
    let made = crate::pdf::board::export_board(&v, Path::new("Board.md"), &ExportOptions::for_note(), None).unwrap();
    let named: Vec<&String> = made.warnings.iter().filter(|w| w.contains("“Bad.md”")).collect();
    assert_eq!(named.len(), 1, "{:?}", made.warnings);
    assert!(named[0].contains(&reason(&v, "Bad.md")), "{named:?}");
}

// spec: BOOK-001, #1488
#[test]
fn book_001_a_folder_whose_notes_cannot_all_be_read_is_an_error_that_names_them_and_a_board_of_such_cards_names_them_in_the_pdf() {
    let (v, _d) = vault("all-bad", &[("T/B1.md", DAMAGED), ("T/B2.md", DAMAGED), ("T/B3.md", DAMAGED), ("T/B4.md", DAMAGED)]);
    // (removing the words in `plan_ordered`'s "no notes to export" error leaves an empty-looking folder)
    let e = book::plan(&v, Path::new("T")).unwrap_err();
    assert!(e.contains("has no notes to export") && e.contains("4 notes could not be read") && e.contains("“T/B1.md”") && e.contains("and 1 more"), "{e}");
    let board: &[u8] = b"---\ntype: board\n---\n# Sprint\n\n## Todo\n\n- [[B1]]\n- [[B2]]\n";
    let (v, _d) = vault("all-bad-board", &[("Board.md", board), ("B1.md", DAMAGED), ("B2.md", DAMAGED)]);
    // (removing the `unreadable` term in the lane filter of `board::plan` drops the lane and its warnings with it)
    let made = crate::pdf::board::export_board(&v, Path::new("Board.md"), &ExportOptions::for_note(), None);
    match made {
        Ok(made) => assert!(["“B1.md”", "“B2.md”"].iter().all(|n| made.warnings.iter().filter(|w| w.contains(n)).count() == 1), "{:?}", made.warnings),
        Err(e) => assert!(e.contains("B1.md") && e.contains("B2.md"), "{e}"),
    }
}
