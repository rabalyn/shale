//! A text box that was opened and never typed into leaves the drawing as it was (DATA-031), shown by the bytes the drawing would
//! write. (A child module of `drawing::ui_tests`, which has the harness.)

use super::*;
use eframe::egui::Event;

/// A rectangle with no `boundElements` key, one with an empty list, a line, an arrow, and a text without words.
const SCENE: &str = r##"{"type":"excalidraw","version":2,"source":"other","elements":[
{"id":"bare","type":"rectangle","x":0,"y":0,"width":160,"height":90,"backgroundColor":"#a5d8ff","seed":1,"version":1,"versionNonce":1,"isDeleted":false},
{"id":"list","type":"rectangle","x":250,"y":0,"width":160,"height":90,"backgroundColor":"#a5d8ff","boundElements":[],"seed":2,"version":1,"versionNonce":1,"isDeleted":false},
{"id":"arrow","type":"arrow","x":0,"y":200,"width":160,"height":0,"points":[[0,0],[160,0]],"boundElements":null,"endArrowhead":"arrow","seed":3,"version":1,"versionNonce":1,"isDeleted":false},
{"id":"blank","type":"text","x":250,"y":200,"width":10,"height":25,"text":"","originalText":"","fontSize":20,"fontFamily":1,"seed":4,"version":1,"versionNonce":1,"isDeleted":false}
],"appState":{},"files":{}}"##;

fn opened() -> (H, DrawingDoc) {
    let mut h = H::new();
    let mut d = DrawingDoc::new(PathBuf::from("empty.excalidraw"), SCENE);
    h.settle(&mut d);
    (h, d)
}

/// Open the box of `id` with Enter, or a new text on the empty canvas when `id` is empty.
fn open(h: &mut H, d: &mut DrawingDoc, id: &str) {
    if id.is_empty() {
        d.ed.tool = Tool::Text;
        let at = H::screen(d, Pos2::new(500.0, 300.0));
        h.click_at(d, at);
    } else {
        d.ed.selection = vec![id.into()];
        let over = H::screen(d, Pos2::new(500.0, 400.0));
        h.frame(d, vec![Event::PointerMoved(over)]);
        h.key(d, Key::Enter, Modifiers::NONE);
    }
    h.settle(d);
    assert!(d.box_is_open(), "{id:?}: no box");
}

fn click_away(h: &mut H, d: &mut DrawingDoc) {
    let at = H::screen(d, Pos2::new(500.0, 400.0));
    h.click_at(d, at);
    h.settle(d);
}

// spec: DATA-031
#[test]
fn data_031_a_box_opened_and_left_empty_changes_no_byte_and_makes_no_step() {
    for id in ["bare", "list", "arrow", "blank", ""] {
        for escape in [false, true] {
            let (mut h, mut d) = opened();
            let before = d.file_text().unwrap();
            open(&mut h, &mut d, id);
            assert_eq!(d.file_text().unwrap(), before, "{id:?}: what is written while the box is open");
            if escape {
                h.key(&mut d, Key::Escape, Modifiers::NONE);
                h.settle(&mut d);
            } else {
                click_away(&mut h, &mut d);
            }
            assert!(!d.box_is_open(), "{id:?}");
            assert_eq!(d.file_text().unwrap(), before, "{id:?} escape {escape}");
            assert!(!d.dirty, "{id:?}: nothing to save");
            assert!(!d.history.can_undo(), "{id:?}: no undo step");
            assert!(d.ed.selection.iter().all(|s| d.scene.elements.iter().any(|e| e.id == *s)), "{id:?}: the selection names what is gone");
        }
    }
}

// spec: DATA-031
#[test]
fn data_031_an_undo_over_an_empty_box_undoes_the_step_before_it() {
    for id in ["bare", ""] {
        let (mut h, mut d) = opened();
        let first = d.file_text().unwrap();
        d.ed.selection = vec!["list".into()];
        d.delete_selection();
        let deleted = d.file_text().unwrap();
        open(&mut h, &mut d, id);
        assert_eq!(d.file_text().unwrap(), deleted, "{id:?}");
        d.undo();
        assert!(!d.box_is_open());
        assert!(!d.history.can_undo(), "{id:?}");
        // the undo of the deletion alone; its elements carry their old state again
        assert_eq!(d.file_text().unwrap(), first, "{id:?}");
    }
}
