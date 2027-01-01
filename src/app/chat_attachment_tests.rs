//! The saved attachment of a deleted chat message stays while something that is open in the window links it, saved or not (#1889, SEC-033). The saved
//! diagrams of an add-on's file format are here too (#1892); one with unsaved changes is in `diagram_tab/edit_tests.rs`, which has the add-on for it.

use super::chat_archive::app_io;
use super::*;
use crate::git::TreeGuard;
use shale_fsio::fault::{self, Fault, Step};
use test_dir::TestDir;

/// A window on a small vault with the note of the chat and one attachment that nothing on disk links.
struct W {
    app: ShaleApp,
    dir: TestDir,
    file: PathBuf,
    /// its name
    name: String,
}

fn world(tag: &str) -> W {
    let dir = TestDir::new(&format!("chat-attachment-{tag}"));
    std::fs::create_dir_all(dir.join("Chat")).unwrap();
    std::fs::write(dir.join("Chat").join("Day.md"), "x\n").unwrap();
    let file = crate::media::save_bytes(TreeGuard::shared_test(), &dir, "pic.png", b"the message's own file", (2026, 11, 20)).unwrap();
    let name = file.file_name().unwrap().to_string_lossy().into_owned();
    let app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    W { app, dir, file, name }
}

impl W {
    /// The message is deleted by its sender; whether its attachment is still there.
    fn stays(&mut self) -> bool {
        let vault = self.app.vault.as_mut().unwrap();
        let mut io = app_io!(self.app, vault, Some(TreeGuard::shared_test()));
        let body = format!("![[{}]]", rel_to_string(&self.file));
        crate::chat::archive::purge::after_deletion(&mut io, &Path::new("Chat").join("Day.md"), "$e:x", &body).unwrap();
        self.dir.join(&self.file).exists()
    }

    /// The drawing `rel` is on disk and open; one shape links `target` in the window only.
    fn drawing(&mut self, rel: &str, text: &str, target: &str) {
        std::fs::write(self.dir.join(rel), text).unwrap();
        let mut d = crate::drawing::DrawingDoc::new(PathBuf::from(rel), text);
        assert!(d.error.is_none(), "{:?}", d.error);
        d.scene.elements[0].extra.insert("link".into(), format!("[[{target}]]").into());
        d.dirty = true;
        self.app.drawings.insert(PathBuf::from(rel), d);
    }

    /// The text file `T.txt` is on disk and open; `typed` is in the window only.
    fn text(&mut self, typed: &str) {
        let abs = self.dir.join("T.txt");
        std::fs::write(&abs, "one\n").unwrap();
        let tab = self.app.text_tabs.entry(PathBuf::from("T.txt")).or_default();
        tab.take_disk(&abs);
        let doc = tab.doc.as_mut().expect("the file is edited");
        doc.text.push_str(typed);
        doc.dirty = true;
    }
}

fn scene() -> crate::drawing::Scene {
    crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap()
}

// spec: SEC-033
// the break: in `AppIo::open_files` answer `vec![]` for `BufferKind::Drawing`; for the plugin's file: in `DrawingDoc::text_to_search` answer `file_text` alone (the scene is compressed in it),
// or in `linked_elsewhere` leave out the open files that are among the `.md` files (`!notes.contains(f)` alone)
#[test]
fn sec_033_an_attachment_that_only_an_unsaved_drawing_links_stays() {
    for (i, (rel, text)) in [("D.excalidraw", scene().to_json()), ("D.excalidraw.md", crate::drawing::excalidraw_md::new_file(&scene()))].iter().enumerate() {
        let mut w = world(&format!("drawing-{i}"));
        let name = w.name.clone();
        w.drawing(rel, text, &name);
        assert!(w.stays(), "{rel} links it in the window");
        // the same with a link to something else: nothing links the attachment, and it goes
        let mut w = world(&format!("drawing-other-{i}"));
        w.drawing(rel, text, "Something else");
        assert!(!w.stays(), "{rel}: nothing links it");
    }
}

// spec: SEC-033
// the break: in `AppIo::open_files` answer `vec![]` for `BufferKind::Text`
#[test]
fn sec_033_an_attachment_that_only_an_unsaved_text_file_links_stays() {
    let mut w = world("text");
    let typed = format!("see {}\n", w.name);
    w.text(&typed);
    assert!(w.stays());
    let mut w = world("text-other");
    w.text("see something else\n");
    assert!(!w.stays(), "nothing links it");
}

// spec: SEC-033, DATA-009
// the break: as above
#[test]
fn sec_033_an_attachment_stays_while_the_save_of_the_text_file_that_links_it_keeps_failing() {
    let mut w = world("failing");
    let typed = format!("see {}\n", w.name);
    w.text(&typed);
    for _ in 0..2 {
        let _full = fault::arm_everywhere(Step::OpenTemp, 0, Fault::NoSpace);
        (1..4).for_each(|n| fault::also(Step::OpenTemp, n, Fault::NoSpace));
        w.app.save_text(TreeGuard::shared_test(), Path::new("T.txt"));
    }
    let doc = w.app.text_tabs[Path::new("T.txt")].doc.as_ref().unwrap();
    assert!(doc.dirty && doc.save_error.is_some(), "the save failed");
    assert_eq!(std::fs::read(w.dir.join("T.txt")).unwrap(), b"one\n");
    assert!(w.stays());
}

// spec: SEC-033
// the break: in `AppIo::open_files` answer `vec![]` for `BufferKind::Note`
#[test]
fn sec_033_an_attachment_that_only_an_open_note_without_a_file_links_stays() {
    let mut w = world("note");
    let text = format!("![[{}]]\n", w.name);
    w.app.notes.insert(PathBuf::from("Lost.md"), NoteDoc::loaded(text, None));
    assert!(!w.dir.join("Lost.md").exists());
    assert!(w.stays());
}

// spec: SEC-033, CHAT-578
// the break: in `AppIo::open_text` give the text of a note that cannot be read too (the buffer is empty, so the note seems to link nothing)
#[test]
fn sec_033_an_attachment_that_an_open_note_that_cannot_be_read_links_stays() {
    let mut w = world("unreadable");
    let mut bytes = format!("![[{}]]\n", w.name).into_bytes();
    bytes.push(0);
    std::fs::write(w.dir.join("Broken.md"), &bytes).unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.app.open(Path::new("Broken.md"), false);
    assert!(w.app.notes[Path::new("Broken.md")].unreadable.is_some(), "the note cannot be read");
    assert!(w.stays());
    assert_eq!(std::fs::read(w.dir.join("Broken.md")).unwrap(), bytes, "the note itself is not touched");
}

/// The attachment of a deleted message with the saved diagram `rel` in the vault: whether it stays, and what the lasting report says.
fn beside(tag: &str, rel: &str, make: impl Fn(&W) -> Vec<u8>, index: Option<(String, bool)>) -> (bool, Vec<crate::git::purge::Reason>) {
    let mut w = world(tag);
    std::fs::write(w.dir.join(rel), make(&w)).unwrap();
    let vault = w.app.vault.as_mut().unwrap();
    vault.set_diagram_suffixes(vec![".boxes".to_string(), ".boxes.xml".to_string()]);
    vault.rescan();
    if let Some((line, on)) = index {
        let text = line.replace("NAME", &w.name.to_uppercase());
        assert!(vault.put_diagrams(vec![crate::vault::Found { rel: PathBuf::from(rel), text, pages: vec!["p".to_string()], on }]));
    }
    let stays = w.stays();
    let report = crate::git::purge::read_report(&crate::git::purge::store_dir(&w.dir).unwrap());
    (stays, report.map(|r| r.remains.iter().map(|m| m.reason).collect()).unwrap_or_default())
}

// spec: SEC-033
// the break: `others_below` without `v.is_candidate(&child)`; for the escaped names: `LAYERS` = 0 in `raw_diagram`
#[test]
fn sec_033_an_attachment_that_a_saved_diagram_links_stays() {
    let link = |target: String| format!("<file><object link=\"{target}\"/></file>").into_bytes();
    assert_eq!(beside("saved", "P.boxes", |w| link(w.name.clone()), None), (true, vec![]));
    assert_eq!(beside("saved-path", "P.boxes", |w| link(rel_to_string(&w.file)), None), (true, vec![]));
    assert_eq!(beside("saved-xml", "P.boxes.xml", |w| link(w.name.replace('.', "&#46;")), None), (true, vec![]), "an entity");
    assert_eq!(beside("saved-percent", "P.boxes", |w| link(w.name.replace('.', "%2E")), None), (true, vec![]), "a percent sign");
    assert_eq!(beside("saved-case", "P.boxes", |w| link(w.name.to_uppercase()), None), (true, vec![]), "another case");
    assert_eq!(beside("saved-other", "P.boxes", |_| link("other.png".to_string()), None), (false, vec![]), "nothing links it");
}

// spec: SEC-033, EXT-363
// the break: `diagram_links_to` answers false; for the add-on that is off: it asks `diagram_index`
#[test]
fn sec_033_an_attachment_that_the_last_index_of_a_diagram_links_stays_with_the_add_on_on_or_off() {
    for on in [true, false] {
        let line = Some(("(P) [[NAME]]".to_string(), on));
        assert_eq!(beside(&format!("index-{on}"), "P.boxes", |_| b"<file/>".to_vec(), line), (true, vec![]), "on: {on}");
    }
}

// spec: SEC-033
// the break: `Seen::Unreadable => {}` in `linked_elsewhere`
#[test]
fn sec_033_an_attachment_stays_and_is_named_beside_a_saved_diagram_that_cannot_be_read() {
    let kept = (true, vec![crate::git::purge::Reason::FileKept]);
    let packed = "7VZNj5sw".repeat(20);
    assert_eq!(beside("packed", "P.boxes", |_| format!("<file><page>{packed}</page></file>").into_bytes(), None), kept);
    assert_eq!(beside("binary", "P.boxes", |_| b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec(), None), kept);
    let picture = format!("<file><object style=\"image=data:image/png,{packed}\"/></file>");
    assert_eq!(beside("picture", "P.boxes", |_| picture.clone().into_bytes(), None), (false, vec![]), "a picture within the diagram is not packed content");
}

// spec: SEC-033
// the break: `linked_elsewhere` looks at the file itself too
#[test]
fn sec_033_an_attachment_that_is_a_packed_diagram_itself_still_goes() {
    let mut w = world("itself");
    let text = format!("<file><page>{}</page></file>", "7VZNj5sw".repeat(20));
    w.file = crate::media::save_bytes(TreeGuard::shared_test(), &w.dir, "sent.boxes", text.as_bytes(), (2026, 11, 20)).unwrap();
    w.app.vault.as_mut().unwrap().set_diagram_suffixes(vec![".boxes".to_string()]);
    assert!(!w.stays());
}
