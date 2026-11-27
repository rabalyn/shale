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
        let root = test_dir::TestDir::new(&format!("include-books-{tag}"));
        for (name, text) in [
            (FOLDER_NOTE, FRONT),
            ("Guide/Intro.md", "# Intro\n"),
            ("Guide/outer.bib", "@book{c, title = {C}}\n"),
            ("Guide/Thesis/Thesis.md", "---\ntitle: The Thesis\nbibliography: refs.bib\n---\nThesis words.\n"),
            ("Guide/Thesis/Chapter.md", "# Chapter\n\n## Setup\n"),
            ("Guide/Thesis/refs.bib", "@book{a, title = {A}}\n"),
        ] {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let app = ShaleApp::build(Options { screenshot: None, vault: Some(root.to_path_buf()), view: None, keys: None }, false);
        let mut w = W { app, root };
        Headless::new().settle(&mut w.app);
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
        (book.top.to_string_lossy().into_owned(), book.counts[at].clone())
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
    w.app.notes.get_mut(Path::new(FOLDER_NOTE)).unwrap().text = on.clone();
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
