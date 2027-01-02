//! The window with the real draw.io helper (EXT-477, DIO-095), not the test helper: what the manifest that ships allows, and what the host's checks make of the files the add-on writes.
//! The helper is started the way the app starts it, from `target/<profile>`, where a build of the workspace puts it.

use super::ui_tests::{window_with, W};
use crate::extension::app::{shipped_dir, system_launchers};
use crate::extension::engine::call::MakeLauncher;
use crate::ui_test_support::HeldClock;
use shale_source_protocol::{EditOp, NewShape, StyleKey};
use std::path::Path;
use std::sync::Arc;
use test_dir::TestDir;

const MANIFEST: &str = include_str!("../../../crates/shale-addon-drawio/manifest.toml");

/// One box with things the add-on does not know, and a comment.
const SMALL: &[u8] = b"<mxfile host=\"x\" extra=\"kept\">\n<!-- kept -->\n<diagram id=\"p1\" name=\"One\">\n<mxGraphModel><root>\n<mxCell id=\"0\"/>\n<mxCell id=\"1\" parent=\"0\"/>\n<mxCell id=\"a\" value=\"A\" style=\"rounded=0;\" custom=\"y\" vertex=\"1\" parent=\"1\">\n<mxGeometry x=\"10\" y=\"10\" width=\"40\" height=\"30\" as=\"geometry\"/>\n</mxCell>\n</root></mxGraphModel>\n</diagram>\n</mxfile>\n";

/// Each file and a box of its first page.
const FILES: [(&str, &str, &[u8]); 7] = [
    ("small", "a", SMALL),
    ("er", "customer", include_bytes!("../../../crates/shale-addon-drawio/tests/fixtures/er.drawio")),
    ("flowchart", "lane", include_bytes!("../../../crates/shale-addon-drawio/tests/fixtures/flowchart.drawio")),
    ("swimlanes", "pool", include_bytes!("../../../crates/shale-addon-drawio/tests/fixtures/swimlanes.drawio")),
    ("two-pages", "a", include_bytes!("../../../crates/shale-addon-drawio/tests/fixtures/two-pages.drawio")),
    ("uml-class", "order", include_bytes!("../../../crates/shale-addon-drawio/tests/fixtures/uml-class.drawio")),
    ("uml-sequence", "frame", include_bytes!("../../../crates/shale-addon-drawio/tests/fixtures/uml-sequence.drawio")),
];

fn world(name: &str, bytes: &[u8]) -> W {
    let exe = std::env::current_exe().expect("the path of the test binary");
    let helper = shipped_dir(&exe, true).join(format!("shale-source-drawio{}", std::env::consts::EXE_SUFFIX));
    // (Windows serves the helper in the program, DIO-096)
    assert!(cfg!(windows) || helper.is_file(), "the helper is not built: {}. Build it first: cargo build --locked -p shale-addon-drawio", helper.display());
    let tag = format!("diagram-real-{name}");
    let root = TestDir::new(&format!("{tag}-run"));
    let launch_root = root.join("launch");
    let launch: MakeLauncher = Arc::new(move |id, _, caps, read, write| system_launchers(&launch_root).sink_launcher(id, helper.clone(), caps, read, write));
    let vault = TestDir::new(&format!("{tag}-vault"));
    crate::fsutil::write_atomic(&vault.join("Plan.drawio"), bytes).unwrap();
    let formats = &MANIFEST[MANIFEST.find("[[file_formats]]").expect("the format")..];
    let mut w = window_with(&tag, vault, None, true, ("drawio", "name = \"draw.io\"", &format!("\n{formats}")), launch);
    // the helper's folders go when its worker is over
    (w.ended.wait, w.ended.then) = (true, Some(root));
    w
}

fn corner(w: &W, id: &str) -> Option<[f64; 2]> {
    let tab = w.app.diagram_tabs.get(Path::new("Plan.drawio"))?;
    let item = tab.shown()?.page.items.iter().find(|i| i.id == id)?;
    Some([item.bounds[0], item.bounds[1]])
}

fn open(w: &mut W, id: &str) {
    w.app.open(Path::new("Plan.drawio"), false);
    w.until("the page is shown", |w| corner(w, id).is_some() && w.app.diagram_tabs.get(Path::new("Plan.drawio")).is_some_and(|t| t.doc.is_some()));
}

fn settled(w: &mut W) {
    w.until("the change is made", |w| w.app.diagram_tabs.get(Path::new("Plan.drawio")).and_then(|t| t.doc.as_ref()).is_some_and(|d| !d.waits()));
}

fn save(w: &mut W) {
    let tree = w.app.hold_sync_tree_following().expect("the tree is free");
    w.app.save_diagram(&tree, Path::new("Plan.drawio"));
    drop(tree);
    w.until("the save is over", |w| w.app.diagram_tabs.saving().next().is_none());
}

fn said(w: &W) -> String {
    w.app.toasts.iter().map(|t| t.0.as_str()).collect::<Vec<_>>().join("\n")
}

/// The lines of a file without the value of `modified`.
fn undated(bytes: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(bytes);
    text.lines()
        .map(|line| match line.split_once(" modified=\"").and_then(|(head, rest)| rest.split_once('"').map(|(_, tail)| (head, tail))) {
            Some((head, tail)) => format!("{head}{tail}"),
            None => line.to_string(),
        })
        .collect()
}

// spec: EXT-477, EXT-353, EXT-355, EXT-356, EXT-366, DIO-095
#[test]
fn ext_477_the_real_drawio_add_on_opens_a_file_for_editing_and_a_move_is_saved_and_read_again() {
    for (name, id, bytes) in FILES {
        let _clock = HeldClock::new();
        let mut w = world(name, bytes);
        open(&mut w, id);
        let before = corner(&w, id).unwrap();
        // break: `.drawio` in `read_only_suffixes` of the add-on's manifest
        w.app.diagram_tabs.tab_mut(Path::new("Plan.drawio")).unwrap().apply(vec![EditOp::Move { ids: vec![id.into()], dx: 5.0, dy: 7.0 }]);
        settled(&mut w);
        assert!(w.app.diagram_tabs.get(Path::new("Plan.drawio")).unwrap().dirty(), "{name}: the box can be moved: {}", said(&w));
        save(&mut w);
        let written = std::fs::read(w.vault.join("Plan.drawio")).unwrap();
        assert!(written != bytes && !w.app.diagram_tabs.get(Path::new("Plan.drawio")).unwrap().dirty(), "{name}: written: {}", said(&w));
        // (the add-on also says when the file was changed, as draw.io does)
        let (old, new) = (undated(bytes), undated(&written));
        let changed = old.iter().zip(&new).filter(|(a, b)| a != b).count();
        assert_eq!((old.len(), changed), (new.len(), 1), "{name}: only the place of the box changed");
        // the file is read again from the disk, by a window that knows nothing of the edit
        let mut again = world(&format!("{name}-again"), &written);
        open(&mut again, id);
        assert_eq!(corner(&again, id), Some([before[0] + 5.0, before[1] + 7.0]), "{name}");
    }
}

// spec: EXT-477, EXT-343, EXT-355, EXT-366
#[test]
fn ext_343_every_change_of_the_window_is_made_by_the_real_drawio_add_on_and_passes_the_check_of_a_save() {
    let _clock = HeldClock::new();
    let mut w = world("all-ops", SMALL);
    open(&mut w, "a");
    let steps: [(&str, EditOp, &str); 6] = [
        ("insert", EditOp::Insert { id: "n".into(), shape: NewShape::Rounded, x: 100.0, y: 10.0, width: 40.0, height: 30.0, text: String::new(), layer: None }, "id=\"n\""),
        ("text", EditOp::SetText { id: "n".into(), text: "New <text> & more".into() }, "New"),
        ("style", EditOp::SetStyle { ids: vec!["n".into()], key: StyleKey::Fill, value: Some("#ff0000".into()) }, "fillColor=#ff0000"),
        ("resize", EditOp::Resize { id: "n".into(), dx: 0.0, dy: 0.0, dw: 17.0, dh: 0.0 }, "width=\"57\""),
        ("connect", EditOp::Connect { id: "c".into(), source: "a".into(), target: "n".into(), layer: None }, "target=\"n\""),
        ("delete", EditOp::Delete { ids: vec!["n".into()] }, "id=\"a\""),
    ];
    for (what, op, written) in steps {
        w.app.diagram_tabs.tab_mut(Path::new("Plan.drawio")).unwrap().apply(vec![op]);
        settled(&mut w);
        assert!(w.app.diagram_tabs.get(Path::new("Plan.drawio")).unwrap().dirty(), "{what}: made: {}", said(&w));
        save(&mut w);
        let file = String::from_utf8(std::fs::read(w.vault.join("Plan.drawio")).unwrap()).unwrap();
        assert!(!w.app.diagram_tabs.get(Path::new("Plan.drawio")).unwrap().dirty() && file.contains(written), "{what}: written: {}\n{file}", said(&w));
        assert!(file.contains("<!-- kept -->") && file.contains("custom=\"y\"") && file.contains("extra=\"kept\""), "{what}: what is not known stays");
    }
    let file = std::fs::read_to_string(w.vault.join("Plan.drawio")).unwrap();
    assert!(!file.contains("id=\"n\""), "the deleted box is gone: {file}");
}

fn do_op(w: &mut W, op: EditOp) {
    w.app.diagram_tabs.tab_mut(Path::new("Plan.drawio")).unwrap().apply(vec![op]);
    settled(w);
}

fn step_back(w: &mut W, again: bool) {
    let tab = w.app.diagram_tabs.tab_mut(Path::new("Plan.drawio")).unwrap();
    if again {
        tab.redo();
    } else {
        tab.undo();
    }
    settled(w);
}

fn saved(w: &mut W, what: &str) -> String {
    save(w);
    assert!(!w.app.diagram_tabs.get(Path::new("Plan.drawio")).unwrap().dirty(), "{what}: written: {}", said(w));
    std::fs::read_to_string(w.vault.join("Plan.drawio")).unwrap()
}

// spec: EXT-353, EXT-355
#[test]
fn ext_353_taking_back_what_was_saved_and_doing_it_again_can_be_saved() {
    let _clock = HeldClock::new();
    let mut w = world("undo-saved", SMALL);
    open(&mut w, "a");
    do_op(&mut w, EditOp::Insert { id: "n".into(), shape: NewShape::Rounded, x: 100.0, y: 10.0, width: 40.0, height: 30.0, text: String::new(), layer: None });
    assert!(saved(&mut w, "insert").contains("id=\"n\""));
    step_back(&mut w, false);
    // break: `removed` of `Editor::apply` taken from the deletes only
    assert!(!saved(&mut w, "undo of the insert").contains("id=\"n\""));
    do_op(&mut w, EditOp::Delete { ids: vec!["a".into()] });
    assert!(!saved(&mut w, "delete").contains("id=\"a\""));
    step_back(&mut w, false);
    assert!(saved(&mut w, "undo of the delete").contains("id=\"a\""));
    step_back(&mut w, true);
    assert!(!saved(&mut w, "redo of the delete").contains("id=\"a\""));
}

/// A box that is locked, one with a formatted text, and one that is free.
const LOCKED: &[u8] = b"<mxfile>\n<diagram id=\"p1\" name=\"One\">\n<mxGraphModel><root>\n<mxCell id=\"0\"/>\n<mxCell id=\"1\" parent=\"0\"/>\n<mxCell id=\"2\" parent=\"0\"/>\n<mxCell id=\"locked\" value=\"L\" style=\"locked=1;\" vertex=\"1\" parent=\"1\"><mxGeometry x=\"10\" y=\"10\" width=\"40\" height=\"30\" as=\"geometry\"/></mxCell>\n<mxCell id=\"rich\" value=\"&lt;b&gt;R&lt;/b&gt;&lt;i&gt;i&lt;/i&gt;\" style=\"html=1;\" vertex=\"1\" parent=\"1\"><mxGeometry x=\"100\" y=\"10\" width=\"40\" height=\"30\" as=\"geometry\"/></mxCell>\n<mxCell id=\"free\" value=\"F\" vertex=\"1\" parent=\"2\"><mxGeometry x=\"200\" y=\"10\" width=\"40\" height=\"30\" as=\"geometry\"/></mxCell>\n</root></mxGraphModel>\n</diagram>\n</mxfile>\n";

fn select(w: &mut W, id: &str) {
    w.app.diagram_tabs.tab_mut(Path::new("Plan.drawio")).unwrap().doc.as_mut().unwrap().selected = Some(id.into());
}

fn doc(w: &W) -> &super::edit::Doc {
    w.app.diagram_tabs.get(Path::new("Plan.drawio")).and_then(|t| t.doc.as_ref()).expect("the edits")
}

// spec: EXT-511
#[test]
fn ext_511_a_text_that_cannot_be_changed_opens_no_field_and_a_locked_item_is_not_deleted() {
    let _clock = HeldClock::new();
    let mut w = world("locked", LOCKED);
    open(&mut w, "free");
    for id in ["rich", "locked"] {
        select(&mut w, id);
        w.app.diagram_tabs.tab_mut(Path::new("Plan.drawio")).unwrap().start_typing();
        // break: the `fixed` arm of `start_typing`; `item.fixed = …` of `Scene::emit`
        assert!(doc(&w).typing.is_none(), "{id}");
    }
    w.until("told why", |w| said(w).contains(&crate::i18n::tr("diagram-text-fixed")));
    w.app.diagram_tabs.tab_mut(Path::new("Plan.drawio")).unwrap().delete_selected();
    settled(&mut w);
    w.until("told it is locked", |w| said(w).contains(&crate::i18n::tr("diagram-item-locked")));
    assert!(!w.app.diagram_tabs.get(Path::new("Plan.drawio")).unwrap().dirty());
}

// spec: EXT-511
#[test]
fn ext_511_the_item_of_a_layer_that_is_hidden_is_not_selected_any_more() {
    let _clock = HeldClock::new();
    let mut w = world("hidden-layer", LOCKED);
    open(&mut w, "free");
    select(&mut w, "free");
    w.app.diagram_tabs.tab_mut(Path::new("Plan.drawio")).unwrap().set_layer("2", false);
    // break: the `!visible` arm of `set_layer`
    assert_eq!(doc(&w).selected, None);
}

// spec: EXT-514, EXT-515, DIO-095
#[test]
fn ext_514_the_real_drawio_add_on_makes_an_empty_diagram_that_can_be_drawn_on_and_saved() {
    let _clock = HeldClock::new();
    let mut made = Vec::new();
    for run in ["first", "second"] {
        let mut w = world(&format!("new-{run}"), SMALL);
        let offer = w.app.diagram_tabs.offers().remove(0);
        assert_eq!((offer.label.as_str(), offer.insert_label().as_str()), ("New draw.io diagram", "Insert new draw.io diagram here"));
        w.app.new_diagram(&offer.key, Path::new(""), None);
        w.until("the diagram is made", |w| !w.app.diagram_tabs.making());
        let name = w.app.with_date_prefix("Diagram.drawio");
        let rel = Path::new(&name);
        let bytes = std::fs::read(w.vault.join(rel)).unwrap_or_else(|e| panic!("{e}: {}", said(&w)));
        w.until("it is shown for editing", |w| w.app.diagram_tabs.get(rel).is_some_and(|t| t.shown().is_some() && t.doc.is_some()));
        w.app.diagram_tabs.tab_mut(rel).unwrap().apply(vec![EditOp::Insert { id: "n".into(), shape: NewShape::Rounded, x: 10.0, y: 10.0, width: 40.0, height: 30.0, text: String::new(), layer: None }]);
        w.until("the box is there", |w| w.app.diagram_tabs.get(rel).and_then(|t| t.doc.as_ref()).is_some_and(|d| !d.waits()));
        let tree = w.app.hold_sync_tree_following().expect("the tree is free");
        w.app.save_diagram(&tree, rel);
        drop(tree);
        w.until("the save is over", |w| w.app.diagram_tabs.saving().next().is_none());
        let saved = std::fs::read(w.vault.join(rel)).unwrap();
        assert!(saved != bytes && String::from_utf8_lossy(&saved).contains("id=\"n\""), "{}", said(&w));
        made.push(bytes);
    }
    assert_eq!(made[0], made[1], "the same bytes each time");
    assert!(made[0].starts_with(b"<mxfile "), "uncompressed XML");
}
