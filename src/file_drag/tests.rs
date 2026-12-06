//! The pure decisions of a drop from the file list (EDIT-210 to EDIT-213, EDIT-215, MAIL-246 to MAIL-248):
//! which text, which attachments and which label, for which items and target, without a window.

use super::decide::{decide, Target, ATTACH_FOLDER_HINT};
use super::links::{self, Item, FOLDER_HINT};
use crate::vault::{rel_to_string, Vault};
use std::path::{Path, PathBuf};

/// A vault with a note, a note whose name is taken twice, a note whose name `[[ ]]` cannot hold, a picture, a PDF, a
/// drawing, another file and a folder with a note in it.
fn vault(tag: &str) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("file-drag-{tag}"));
    for dir in ["Sub", "Folder"] {
        std::fs::create_dir_all(d.join(dir)).unwrap();
    }
    for (name, text) in [("Alpha.md", "alpha\n"), ("Plan.md", "root plan\n"), ("Sub/Plan.md", "sub plan\n"), ("Sub/Other.md", "other\n"), ("Odd #1.md", "odd\n"), ("Folder/Inner.md", "inner\n"), ("data.csv", "a,b\n")] {
        crate::fsutil::write_atomic(&d.join(name), text.as_bytes()).unwrap();
    }
    crate::fsutil::write_atomic(&d.join("pic.png"), &[0x89, b'P', b'N', b'G']).unwrap();
    crate::fsutil::write_atomic(&d.join("Doc.pdf"), b"%PDF-1.4\n").unwrap();
    crate::fsutil::write_atomic(&d.join("Sketch.excalidraw"), crate::drawing::SAMPLE_SCENE.as_bytes()).unwrap();
    (Vault::open(&d).unwrap(), d)
}

fn paths(list: &[&str]) -> Vec<PathBuf> {
    list.iter().map(PathBuf::from).collect()
}

// spec: EDIT-211
#[test]
fn edit_211_a_note_is_a_wiki_link_and_a_picture_drawing_or_pdf_is_an_embed() {
    let (v, _d) = vault("forms");
    let link = |rel: &str| links::link_for(&v, Path::new(rel), None).unwrap();
    assert_eq!(link("Alpha.md"), "[[Alpha]]", "a note: its name without .md");
    assert_eq!(link("pic.png"), "![[pic.png]]", "a picture is an embed");
    assert_eq!(link("Doc.pdf"), "![[Doc.pdf]]", "a PDF is an embed");
    assert_eq!(link("Sketch.excalidraw"), "![[Sketch.excalidraw]]", "a drawing is an embed");
    assert_eq!(link("data.csv"), "[[data.csv]]", "another file is a link");
    let kinds: Vec<_> = ["Alpha.md", "pic.png", "Doc.pdf", "Sketch.excalidraw", "data.csv", "Folder", "Missing.md"].iter().map(|r| links::kind_of(&v, Path::new(r))).collect();
    assert_eq!(kinds, [Some(Item::Note), Some(Item::Embed), Some(Item::Embed), Some(Item::Embed), Some(Item::File), Some(Item::Folder), None]);
}

// spec: EDIT-211
#[test]
fn edit_211_the_target_is_the_name_when_it_finds_the_file_from_the_note_else_the_vault_path() {
    let (v, _d) = vault("names");
    let sub_plan = Path::new("Sub").join("Plan.md");
    // from a note next to it the name finds it; from the top of the vault, and from no note, the other `Plan` wins
    assert_eq!(links::link_for(&v, &sub_plan, Some(&Path::new("Sub").join("Other.md"))).unwrap(), "[[Plan]]");
    let by_path = format!("[[{}]]", rel_to_string(&Path::new("Sub").join("Plan")));
    assert_eq!(links::link_for(&v, &sub_plan, Some(Path::new("Alpha.md"))).unwrap(), by_path);
    assert_eq!(links::link_for(&v, &sub_plan, None).unwrap(), by_path);
    assert_eq!(links::link_for(&v, Path::new("Plan.md"), None).unwrap(), "[[Plan]]");
}

// spec: EDIT-211
#[test]
fn edit_211_a_name_that_wiki_brackets_cannot_hold_becomes_a_markdown_link_with_the_path() {
    let (v, _d) = vault("markdown");
    assert_eq!(links::link_for(&v, Path::new("Odd #1.md"), None).unwrap(), "[Odd #1](<Odd %231.md>)");
}

// spec: EDIT-212
#[test]
fn edit_212_several_items_give_one_link_per_line_in_the_order_dragged() {
    let (v, _d) = vault("several");
    let l = links::for_items(&v, &paths(&["pic.png", "Alpha.md", "data.csv"]), None);
    assert_eq!(l.text, "![[pic.png]]\n[[Alpha]]\n[[data.csv]]");
    assert_eq!((l.count, l.embeds, l.folders), (3, 1, 0));
    let one = links::for_items(&v, &paths(&["Alpha.md"]), None);
    assert_eq!(one.text, "[[Alpha]]", "one item is one inline link without a line break");
}

// spec: EDIT-212
#[test]
fn edit_212_links_of_several_lines_get_line_breaks_around_them_where_the_place_is_inside_a_line() {
    let two = "[[A]]\n[[B]]";
    assert_eq!(links::insert_at("one\ntwo\n", 0, two).unwrap(), "[[A]]\n[[B]]\none\ntwo\n", "at the start of a line: nothing before");
    assert_eq!(links::insert_at("one\ntwo\n", 4, two).unwrap(), "one\n[[A]]\n[[B]]\ntwo\n", "at a line's start: nothing before, a break after");
    assert_eq!(links::insert_at("onetwo", 3, two).unwrap(), "one\n[[A]]\n[[B]]\ntwo", "inside a line: a break each side");
    assert_eq!(links::insert_at("one", 3, two).unwrap(), "one\n[[A]]\n[[B]]", "at the end of the text: a break before only");
    assert_eq!(links::insert_at("onetwo", 3, "[[A]]").unwrap(), "one[[A]]two", "one link goes inline");
    assert_eq!(links::insert_at("äö", 1, "[[A]]"), None, "not a place of the text");
    assert_eq!(links::insert_at("ab", 9, "[[A]]"), None);
    assert_eq!(links::insert_at("ab", 1, ""), None, "nothing to put in");
}

// spec: EDIT-213
#[test]
fn edit_213_a_folder_inserts_nothing_and_the_others_of_several_are_linked() {
    let (v, _d) = vault("folder");
    assert_eq!(links::link_for(&v, Path::new("Folder"), None), None);
    let l = links::for_items(&v, &paths(&["Folder", "Alpha.md", "Missing.md"]), None);
    assert_eq!((l.text.as_str(), l.count, l.folders), ("[[Alpha]]", 1, 1), "a folder is left out, a stale entry is ignored");
    let d = decide(&v, &paths(&["Folder"]), Target::Editor, None);
    assert!(d.is_noop() && d.label == "Can't drop a folder" && d.hint == Some(FOLDER_HINT), "{d:?}");
    let mixed = decide(&v, &paths(&["Folder", "Alpha.md"]), Target::Editor, None);
    assert!(!mixed.is_noop() && mixed.hint.is_none() && mixed.insert == "[[Alpha]]", "{mixed:?}");
}

// spec: EDIT-215
#[test]
fn edit_215_the_label_says_what_the_drop_does_on_a_note() {
    let (v, _d) = vault("label");
    let label = |items: &[&str]| decide(&v, &paths(items), Target::Editor, None).label;
    assert_eq!(label(&["Alpha.md"]), "Insert link");
    assert_eq!(label(&["pic.png"]), "Insert embed");
    assert_eq!(label(&["Alpha.md", "pic.png", "data.csv"]), "Insert 3 links");
    assert_eq!(label(&["Folder"]), "Can't drop a folder");
    assert_eq!(label(&["Missing.md"]), "Can't drop this");
    let d = decide(&v, &paths(&["Alpha.md", "Sketch.excalidraw"]), Target::Editor, None);
    assert!(d.attach.is_empty(), "nothing is attached to a note: {d:?}");
}

// spec: MAIL-246
#[test]
fn mail_246_a_drop_on_the_window_attaches_every_file_and_a_note_too() {
    let (v, _d) = vault("attach");
    let d = decide(&v, &paths(&["Alpha.md", "pic.png"]), Target::Mail, None);
    assert_eq!((d.insert.as_str(), d.attach.clone(), d.label.as_str()), ("", paths(&["Alpha.md", "pic.png"]), "Attach 2 files"));
    assert_eq!(decide(&v, &paths(&["Doc.pdf"]), Target::Mail, None).label, "Attach");
    // a non-note file dropped on the body's text is attached too
    let d = decide(&v, &paths(&["Doc.pdf"]), Target::MailBody, None);
    assert_eq!((d.insert.as_str(), d.attach, d.label.as_str()), ("", paths(&["Doc.pdf"]), "Attach"));
}

// spec: MAIL-247
#[test]
fn mail_247_a_note_dropped_on_the_body_is_a_link_in_it_and_is_not_attached() {
    let (v, _d) = vault("body");
    let d = decide(&v, &paths(&["Alpha.md"]), Target::MailBody, None);
    assert_eq!((d.insert.as_str(), d.attach.is_empty(), d.label.as_str()), ("[[Alpha]]", true, "Insert link"));
    // the name is the one of a link written in no note: the path when the name is not the one that wins
    let d = decide(&v, &paths(&["Sub/Plan.md"]), Target::MailBody, Some(Path::new("Sub/Other.md")));
    assert_eq!(d.insert, format!("[[{}]]", rel_to_string(&Path::new("Sub").join("Plan"))), "{d:?}");
    // a note and a picture: a link and an attachment, said together
    let d = decide(&v, &paths(&["Alpha.md", "pic.png"]), Target::MailBody, None);
    assert_eq!((d.insert.as_str(), d.attach, d.label.as_str()), ("[[Alpha]]", paths(&["pic.png"]), "Insert link and Attach"));
}

// spec: MAIL-248
#[test]
fn mail_248_a_folder_dropped_on_the_mail_attaches_nothing_and_says_so() {
    let (v, _d) = vault("mailfolder");
    for target in [Target::Mail, Target::MailBody] {
        let d = decide(&v, &paths(&["Folder"]), target, None);
        assert!(d.is_noop() && d.label == "Can't drop a folder" && d.hint == Some(ATTACH_FOLDER_HINT), "{target:?}: {d:?}");
    }
    let d = decide(&v, &paths(&["Folder", "pic.png"]), Target::Mail, None);
    assert_eq!(d.attach, paths(&["pic.png"]), "the folder is left out and the file attached");
}
