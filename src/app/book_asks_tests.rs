//! The export dialog's button "Make it the folder's note" and "Save as the folder's order" write into the vault (BOOK-034, BOOK-038):
//! through the front matter writer, the other properties stay, and a folder without a folder note gets one.

use super::{Modal, Options, ShaleApp};
use crate::pdf::export_dialog::ExportDialog;
use crate::ui_test_support::Headless;
use std::path::{Path, PathBuf};

// (`created:` is there already: a checked save of a note without it adds it once, VAULT-045)
const STAMP: &str = "created: 2026-01-02T03:04:05+01:00";

struct W {
    app: ShaleApp,
    root: test_dir::TestDir,
}

impl W {
    fn new(tag: &str) -> W {
        let root = test_dir::TestDir::new(&format!("book-asks-{tag}"));
        for (name, text) in [
            ("Guide/index.md", format!("---\ntitle: The Guide\norder: [Intro, Sub]\n{STAMP}\n---\nGuide words.\n")),
            ("Guide/Intro.md", "# Intro\n".to_string()),
            ("Guide/Sub/Sub.md", format!("---\ntitle: Sub title\n# kept as written\ntags:\n  - one\n{STAMP}\n---\nSub words.\n")),
            ("Guide/Sub/s1.md", "# s1\n".to_string()),
            ("Guide/Sub/s2.md", "# s2\n".to_string()),
            ("Guide/Sub/s3.md", "# s3\n".to_string()),
            ("Guide/Loose/a.md", "# a\n".to_string()),
            ("Guide/Loose/b.md", "# b\n".to_string()),
            ("Thesis/261213_Thesis (HsH).md", format!("---\norder: [02 Two, 01 One]\nsubtitle: A study\n{STAMP}\n---\nIntro.\n")),
            ("Thesis/01 One.md", "# One\n".to_string()),
            ("Thesis/02 Two.md", "# Two\n".to_string()),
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

    fn dialog(&mut self) -> Box<ExportDialog> {
        let Some(Modal::Export(d)) = self.app.modal.take() else { panic!("the export dialog") };
        d
    }

    fn file(&self, rel: &str) -> String {
        std::fs::read_to_string(self.root.join(rel)).unwrap()
    }

    /// The titles of the reading order of the dialog's book, in order.
    fn titles(d: &ExportDialog) -> Vec<String> {
        d.book.as_ref().unwrap().plan.as_ref().unwrap().lines().iter().map(|l| l.title.clone()).collect()
    }
}

// spec: BOOK-034, BOOK-036
#[test]
fn book_034_the_button_writes_folder_note_true_and_the_dialog_reads_the_note_as_the_folders() {
    let note = PathBuf::from("Thesis").join("261213_Thesis (HsH).md");
    // the dialog of the folder
    let mut w = W::new("mark-folder");
    w.app.open_export_folder_dialog(Path::new("Thesis"));
    let mut d = w.dialog();
    assert_eq!(W::titles(&d), ["01 One", "02 Two", "Thesis (HsH)"], "the note is an ordinary chapter: order: is not read");
    assert_eq!(d.book_warnings.len(), 1);
    d.folder_note_asked = Some(note.clone());
    w.app.book_dialog_asks(&mut d);
    assert!(d.folder_note_asked.is_none() && d.book_warnings.is_empty(), "{:?}", d.book_warnings);
    let text = w.file("Thesis/261213_Thesis (HsH).md");
    assert!(text.contains("folder-note: true\n") && text.contains("order: [02 Two, 01 One]\n") && text.contains("subtitle: A study\n") && text.ends_with("---\nIntro.\n"), "{text}");
    assert_eq!(W::titles(&d), ["02 Two", "01 One"], "the dialog is made again: now the order is read and the note is the book's introduction");
    // the dialog of the note
    let mut w = W::new("mark-note");
    w.app.open_export_dialog(&note);
    let mut d = w.dialog();
    assert_eq!(d.book_warnings.len(), 1);
    d.folder_note_asked = Some(note.clone());
    w.app.book_dialog_asks(&mut d);
    assert!(d.book_warnings.is_empty());
    assert!(w.file("Thesis/261213_Thesis (HsH).md").contains("folder-note: true\n"));
}

// spec: BOOK-038
#[test]
fn book_038_save_writes_the_order_into_the_folder_note_of_each_moved_folder_and_keeps_its_other_properties() {
    let mut w = W::new("save");
    w.app.open_export_folder_dialog(Path::new("Guide"));
    let mut d = w.dialog();
    // the top folder: `order: [Intro, Sub]` was a flow list and stays one; the subfolder: its note with a comment and a block list
    d.book.as_mut().unwrap().move_to(false, Path::new("Guide"), "Sub", "Intro");
    d.book.as_mut().unwrap().move_to(false, Path::new("Guide/Sub"), "s3", "s1");
    let saves = d.book.as_ref().unwrap().order_saves(false);
    assert_eq!(saves.len(), 2);
    assert!(saves.iter().all(|s| s.note.is_some()));
    d.book.as_mut().unwrap().save_order_asked = true;
    w.app.book_dialog_asks(&mut d);
    assert!(!d.book.as_ref().unwrap().save_order_asked && !d.book.as_ref().unwrap().order_changed(), "the folders say this order now");
    let top = w.file("Guide/index.md");
    assert!(top.contains("order: [Sub, Intro, Loose]\n") && top.contains("title: The Guide\n") && top.ends_with("---\nGuide words.\n"), "{top}");
    let sub = w.file("Guide/Sub/Sub.md");
    for kept in ["title: Sub title\n", "# kept as written\n", "tags:\n  - one\n", "---\nSub words.\n"] {
        assert!(sub.contains(kept), "{kept}: {sub}");
    }
    assert!(sub.contains("order:") && sub.find("- s3").unwrap() < sub.find("- s1").unwrap() && sub.find("- s1").unwrap() < sub.find("- s2").unwrap(), "{sub}");
    // BOOK-003 reads it: the dialog's plan after the save is the one of a vault opened again
    let again = crate::vault::Vault::open(&w.root).unwrap();
    let plan = crate::pdf::book::plan(&again, Path::new("Guide")).unwrap();
    assert_eq!(plan.lines().iter().map(|l| l.title.clone()).collect::<Vec<_>>(), ["Sub title", "s3", "s1", "s2", "Intro", "Loose", "a", "b"]);
    assert_eq!(W::titles(&d), ["Sub title", "s3", "s1", "s2", "Intro", "Loose", "a", "b"]);
}

// spec: BOOK-038, BOOK-039
#[test]
fn book_038_a_folder_without_a_folder_note_gets_one_named_like_it_with_only_the_order() {
    let mut w = W::new("create");
    w.app.open_export_folder_dialog(Path::new("Guide"));
    let mut d = w.dialog();
    d.book.as_mut().unwrap().move_to(false, Path::new("Guide/Loose"), "b", "a");
    let saves = d.book.as_ref().unwrap().order_saves(false);
    assert_eq!(saves.len(), 1);
    assert_eq!((saves[0].dir.as_path(), saves[0].note.as_ref()), (Path::new("Guide/Loose"), None), "the button offers to make the note");
    assert!(!Path::new(&w.root.join("Guide/Loose/Loose.md")).exists());
    d.book.as_mut().unwrap().save_order_asked = true;
    w.app.book_dialog_asks(&mut d);
    let text = w.file("Guide/Loose/Loose.md");
    assert!(text.starts_with("---\n") && text.contains("order:") && text.find("- b").unwrap() < text.find("- a").unwrap(), "{text}");
    assert_eq!(text.lines().filter(|l| !l.trim().is_empty() && *l != "---").filter(|l| !l.starts_with("created") && !l.starts_with("modified")).count(), 3, "only order: and its two names: {text}");
    // it is the folder's note now: the folder is a part with it, and the order is read from it
    let again = crate::vault::Vault::open(&w.root).unwrap();
    let plan = crate::pdf::book::plan(&again, Path::new("Guide")).unwrap();
    assert_eq!(plan.lines().iter().map(|l| l.title.clone()).collect::<Vec<_>>(), ["Intro", "Sub title", "s1", "s2", "s3", "Loose", "b", "a"]);
    assert_eq!(W::titles(&d), ["Intro", "Sub title", "s1", "s2", "s3", "Loose", "b", "a"], "the dialog shows the folders' order again");
}

// spec: SYNC-152, BOOK-038
#[test]
fn sync_152_a_folder_note_for_the_order_is_not_made_while_the_files_are_busy_and_the_order_stays_in_the_dialog() {
    let mut w = W::new("create-busy");
    w.app.open_export_folder_dialog(Path::new("Guide"));
    let mut d = w.dialog();
    d.book.as_mut().unwrap().move_to(false, Path::new("Guide/Loose"), "b", "a");
    d.book.as_mut().unwrap().save_order_asked = true;
    let held = w.app.sync.tree.try_hold().expect("a new window has the files free");
    w.app.book_dialog_asks(&mut d);
    assert!(!w.root.join("Guide/Loose/Loose.md").exists(), "no note was made");
    assert!(d.book.as_ref().unwrap().order_changed(), "the dialog keeps the order");
    assert!(w.app.toasts.iter().any(|(m, _)| *m == crate::i18n::tr("templates-tree-busy")), "{:?}", w.app.toasts.iter().map(|t| &t.0).collect::<Vec<_>>());
    assert_eq!(w.app.sync.tree.waits_here(), 0, "the window did not wait for the lock");
    drop(held);
    // the break: take the `try_hold_sync_tree` out of `write_order` and the note is made under a lock that somebody else holds
    d.book.as_mut().unwrap().save_order_asked = true;
    w.app.book_dialog_asks(&mut d);
    assert!(w.root.join("Guide/Loose/Loose.md").exists(), "once the files are free the note is made");
}
