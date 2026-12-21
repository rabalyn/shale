//! The export dialog's box "Include the books of their own as parts" writes `print-include-books` into the top folder note
//! (BOOK-026, #781): the rest of the front matter stays, the default removes the key, a note that cannot be saved is not changed,
//! and the numbers of the notes of the part on the screen follow at once.

use super::{Modal, Options, ShaleApp};
use crate::ui_test_support::Headless;
use std::path::Path;

const FOLDER_NOTE: &str = "Guide/index.md";
// (`created:` is there already: a checked save of a note without it adds it once, VAULT-045)
const FRONT: &str = "---\ntitle: The Guide\n# kept as written\norder: [Intro, Thesis]\ntags:\n  - one\n  - two\nbibliography: outer.bib\ncreated: 2026-01-02T03:04:05+01:00\n---\nGuide words.\n";

struct W {
    app: ShaleApp,
    root: test_dir::TestDir,
}

impl W {
    fn new(tag: &str) -> W {
        W::with_mark(tag, "")
    }

    /// The window of a vault whose folder note starts with `mark` (a byte order mark that another program put there, or nothing).
    fn with_mark(tag: &str, mark: &str) -> W {
        let root = test_dir::TestDir::new(&format!("include-books-{tag}"));
        let folder_note = format!("{mark}{FRONT}");
        for (name, text) in [
            (FOLDER_NOTE, folder_note.as_str()),
            ("Guide/Intro.md", "# Intro\n"),
            ("Guide/outer.bib", "@book{c, title = {C}}\n"),
            ("Guide/Thesis/Thesis.md", "---\ntitle: The Thesis\nbibliography: refs.bib\n---\nThesis words.\n"),
            ("Guide/Thesis/Chapter.md", "# Chapter\n\n## Setup\n"),
            ("Guide/Thesis/refs.bib", "@book{a, title = {A}}\n"),
            ("Loose/Alone.md", "# Alone\n\n## Part\n"),
        ] {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let app = ShaleApp::build(Options { screenshot: None, vault: Some(root.to_path_buf()), view: None, keys: None }, false);
        let mut w = W { app, root };
        Headless::new_held().settle(&mut w.app);
        w
    }

    /// The dialog of the folder, the box set to `on` as a click does, and what the window then does about it.
    fn box_is(&mut self, on: bool) {
        self.app.open_export_folder_dialog(Path::new("Guide"));
        let Some(Modal::Export(mut d)) = self.app.modal.take() else { panic!("the export dialog") };
        d.opts.include_books = on;
        self.app.write_include_books(&mut d, on);
        assert_eq!(d.include_books_asked, None, "the window took the answer");
        self.app.modal = Some(Modal::Export(d));
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.root.join(FOLDER_NOTE)).unwrap()
    }

    /// What the screen numbers `Guide/Thesis/Chapter.md` with: the book it is in and its number.
    fn chapter_number(&self) -> (String, Option<String>) {
        let book = self.app.thesis_book(Path::new("Guide/Thesis/Chapter.md")).expect("the chapter is in a book");
        let at = book.notes.iter().position(|(n, _)| n.ends_with("Chapter.md")).unwrap();
        (crate::vault::rel_to_string(&book.top), book.counts[at].clone())
    }
}

// spec: BOOK-026
#[test]
fn book_026_the_box_writes_the_property_into_the_folder_note_and_the_default_removes_it_and_the_rest_stays() {
    let mut w = W::new("write");
    assert_eq!(w.file(), FRONT);
    w.box_is(true);
    let on = w.file();
    assert_eq!(on, FRONT.replace("created: 2026-01-02T03:04:05+01:00\n---", "created: 2026-01-02T03:04:05+01:00\nprint-include-books: true\n---"), "one line more, the rest as it was");
    // another change of the box to the same state changes nothing, and back to the default takes the line away again
    w.box_is(true);
    assert_eq!(w.file(), on);
    w.box_is(false);
    assert_eq!(w.file(), FRONT, "exactly the note as it was");
}

// spec: BOOK-026, DATA-026
#[test]
fn data_026_the_box_writes_into_a_folder_note_with_a_byte_order_mark_keeps_the_mark_once_and_the_property_in_the_one_block() {
    let mut w = W::with_mark("mark", "\u{feff}");
    // the break: in `set_note_value_checked` read the text with `fsutil::read_to_string` (the property is put above the mark, in a second block, and the stamp is over the text with the mark: a conflict); or `write_form` of `save_checked` without the file's mark
    w.box_is(true);
    let on = w.file();
    assert_eq!(on, format!("\u{feff}{}", FRONT.replace("created: 2026-01-02T03:04:05+01:00\n---", "created: 2026-01-02T03:04:05+01:00\nprint-include-books: true\n---")), "one line more, one mark, the rest as it was");
    assert_eq!(on.matches('\u{feff}').count(), 1);
    w.box_is(false);
    assert_eq!(w.file(), format!("\u{feff}{FRONT}"), "back to exactly the note as it was, mark included");
}

// spec: BOOK-026, BOOK-025
#[test]
fn book_026_the_numbers_on_the_screen_follow_the_box_at_once() {
    let mut w = W::new("numbers");
    assert_eq!(w.chapter_number(), ("Guide/Thesis/Thesis.md".to_string(), Some("1".to_string())), "a book of its own, counted from 1");
    w.box_is(true);
    assert_eq!(w.chapter_number(), ("Guide/Thesis/Thesis.md".to_string(), Some("2.1".to_string())), "a part of the guide as the export prints it");
    w.box_is(false);
    assert_eq!(w.chapter_number().1.as_deref(), Some("1"));
    // a change of the folder note by hand shows as well: the book key covers the folder note
    let on = FRONT.replace("---\nGuide", "print-include-books: true\n---\nGuide");
    w.app.notes.get_mut(Path::new(FOLDER_NOTE)).unwrap().text = on.clone().into();
    w.app.vault.as_mut().unwrap().set_note_text(Path::new(FOLDER_NOTE), &on);
    assert_eq!(w.chapter_number().1.as_deref(), Some("2.1"));
}

// spec: BOOK-026
#[cfg(unix)]
#[test]
fn book_026_a_folder_note_that_cannot_be_saved_is_not_changed_the_box_goes_back_and_a_message_says_so() {
    use std::os::unix::fs::PermissionsExt;
    let mut w = W::new("refused");
    let dir = w.root.join("Guide");
    // nothing can be written into the folder: the checked save is refused
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    struct Restore(std::path::PathBuf);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
    }
    let _restore = Restore(dir);
    if std::fs::write(w.root.join("Guide/probe"), "x").is_ok() {
        return; // running with rights that ignore the mode (root): the refusal cannot be made
    }
    w.app.open_export_folder_dialog(Path::new("Guide"));
    let Some(Modal::Export(mut d)) = w.app.modal.take() else { panic!("the export dialog") };
    d.opts.include_books = true;
    w.app.write_include_books(&mut d, true);
    assert_eq!(w.file(), FRONT, "nothing changed on disk");
    assert_eq!(w.app.notes.get(Path::new(FOLDER_NOTE)).map(|d| (d.text.as_str(), d.dirty)), Some((FRONT, false)), "and the open note is as it was");
    assert!(!d.opts.include_books, "the box is back where it was");
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("could not be saved")), "{:?}", w.app.toasts);
    assert_eq!(w.chapter_number().1.as_deref(), Some("1"), "and the numbers did not move");
}

// spec: BOOK-025
#[test]
fn book_025_the_outline_and_the_link_preview_number_the_headings_of_a_chapter_as_the_book_does_and_a_note_outside_a_book_from_one() {
    use crate::link_preview::{content_for, Content, Target};
    let mut w = W::new("outline-preview");
    let chapter = Path::new("Guide/Thesis/Chapter.md");
    let text = "# Chapter\n\n## Setup\n";
    // what the outline draws, with the numbers it asks for (the rule of the editor and the reading view)
    let outline = |w: &W, rel: &Path, text: &str| {
        let numbers = crate::reader::Extras::numbers_with(text, true, w.app.book_heading_numbers(rel).as_deref());
        let mut numbers: Vec<_> = numbers.into_iter().collect();
        numbers.sort();
        numbers
    };
    let preview = |w: &W, rel: &str, heading: &str| {
        let target = Target::Link { target: rel.into(), heading: Some(heading.into()), from: "Guide/Intro.md".into() };
        let vault = w.app.vault.as_ref().unwrap();
        let Content::Note { numbers, .. } = content_for(&eframe::egui::Context::default(), &target, vault, &|r| vault.notes.get(r).map(|n| n.text.clone()), true, &|r| w.app.book_heading_numbers(r)) else { panic!("a note") };
        let mut numbers: Vec<_> = numbers.into_iter().collect();
        numbers.sort();
        numbers
    };
    let pairs = |v: &[(usize, &str)]| v.iter().map(|(l, n)| (*l, n.to_string())).collect::<Vec<_>>();
    // a book of its own: counted from 1
    assert_eq!(outline(&w, chapter, text), pairs(&[(0, "1"), (2, "1.1")]));
    assert_eq!(preview(&w, "Chapter", "Setup"), pairs(&[(0, "1.1")]), "the preview starts at the heading and keeps its number");
    // a part of the guide: the number of the export, in the outline and in the preview
    w.box_is(true);
    assert_eq!(outline(&w, chapter, text), pairs(&[(0, "2.1"), (2, "2.1.1")]));
    assert_eq!(preview(&w, "Chapter", "Setup"), pairs(&[(0, "2.1.1")]));
    assert_eq!(preview(&w, "Chapter", "Chapter"), pairs(&[(0, "2.1"), (2, "2.1.1")]));
    // asked again, the numbers are the ones kept: no second look at the book
    let (a, b) = (w.app.book_heading_numbers(chapter).unwrap(), w.app.book_heading_numbers(chapter).unwrap());
    assert!(std::sync::Arc::ptr_eq(&a, &b));
    // a note outside a book is numbered from 1, and numbering off draws none
    let alone = Path::new("Loose/Alone.md");
    assert!(w.app.book_heading_numbers(alone).is_none());
    assert_eq!(outline(&w, alone, "# Alone\n\n## Part\n"), pairs(&[(0, "1"), (2, "1.1")]));
    assert_eq!(preview(&w, "Alone", "Part"), pairs(&[(0, "1.1")]));
    assert!(crate::reader::Extras::numbers_with(text, false, w.app.book_heading_numbers(chapter).as_deref()).is_empty());
}
