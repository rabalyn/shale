//! The common set of tests of a board (SHAPE-101) on both file types of a drawing. (A child module of `drawing`.)

use super::*;
use crate::draw_editor::Document;
use crate::limits::MAX_DRAWING_ELEMENTS;
use crate::shapes::board::Handle;
use crate::shapes::board_contract::{check_format, Rig};
use crate::shapes::board_file::{BoardFile, Edit, Measure, PlacedShape, Point, Refused, Step};
use crate::shapes::Origin;

/// A drawing of the Obsidian plugin with nothing in it: the common set counts what it places itself.
const EMPTY_PLUGIN: &str = "---\n\nexcalidraw-plugin: parsed\ntags: [excalidraw]\n\n---\n# Excalidraw Data\n\n## Text Elements\n%%\n## Drawing\n```json\n{\"type\":\"excalidraw\",\"version\":2,\"source\":\"\",\"elements\":[],\"appState\":{},\"files\":{}}\n```\n%%\n";

struct Drawings {
    name: &'static str,
    /// the text of a new file
    new: &'static str,
}

fn open(name: &str, text: &str) -> DrawingDoc {
    DrawingDoc::new(PathBuf::from(name), text)
}

impl Rig for Drawings {
    type File = DrawingDoc;

    fn empty(&self) -> DrawingDoc {
        let d = open(self.name, self.new);
        assert_eq!(d.error, None);
        d
    }

    fn foreign(&self) -> DrawingDoc {
        let mut d = self.empty();
        let mut e = d.new_element("diamond", Pos2::new(-900.0, -900.0));
        e.extra.insert("keptByNobody".into(), json!("foreign-content"));
        d.scene.elements.push(e);
        self.reopen(&d)
    }

    fn refusing(&self) -> Vec<(DrawingDoc, Refused)> {
        let mut locked = self.empty();
        locked.read_only = Some("why".into());
        let canvas = open("a.canvas", r#"{"nodes":[],"edges":[]}"#);
        let broken = open(self.name, "{ not json");
        vec![(locked, Refused::ReadOnly), (canvas, Refused::ReadOnly), (broken, Refused::Unreadable)]
    }

    fn nearly_full(&self) -> DrawingDoc {
        let mut d = self.empty();
        let filler = d.new_element("rectangle", Pos2::ZERO);
        // the device of the set takes fourteen elements: the nine of its body, texts and dots, and the five of its picture and mark
        d.scene.elements.resize(MAX_DRAWING_ELEMENTS - 14, filler);
        d
    }

    fn bytes(&self, d: &DrawingDoc) -> String {
        // a file that is never written, and a full one (writing it takes long), is compared as its scene
        if d.scene.elements.len() > 1_000 {
            return d.scene.to_json();
        }
        d.file_text().unwrap_or_else(|_| d.scene.to_json())
    }

    fn holds(&self, d: &DrawingDoc, text: &str) -> bool {
        d.scene.to_json().contains(text)
    }

    fn reopen(&self, d: &DrawingDoc) -> DrawingDoc {
        open(self.name, &d.file_text().unwrap())
    }

    fn undo(&self, d: &mut DrawingDoc) {
        d.undo();
    }

    fn undo_depth(&self, d: &DrawingDoc) -> usize {
        d.history.undo_len()
    }

    fn change_by_hand(&self, d: &mut DrawingDoc) {
        d.begin_step();
        d.move_by(Vec2::new(7.0, 0.0));
    }

    fn damage(&self, d: &mut DrawingDoc, device: &Handle) {
        let body = d.scene.elements.iter_mut().find(|e| e.id == device.raw()).unwrap();
        body.extra.insert("customData".into(), json!({"shale": {"part": "device"}, "note": "damaged-but-kept"}));
        d.changed();
    }

    fn note(&self, d: &mut DrawingDoc, device: &Handle) {
        let body = d.scene.elements.iter_mut().find(|e| e.id == device.raw()).unwrap();
        let ours = body.extra.get_mut("customData").and_then(|c| c.get_mut("shale")).and_then(|s| s.as_object_mut()).unwrap();
        ours.insert("addedLater".into(), json!("foreign-note"));
        d.changed();
    }

    fn second_page(&self, _: &DrawingDoc) -> Option<Handle> {
        None
    }

    fn measure(&self) -> Box<Measure<'static>> {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
        Document::measure(&self.empty(), &ctx)
    }

    fn work(&self, d: &DrawingDoc) -> usize {
        board::read_board(&d.scene).steps
    }
}

// spec: SHAPE-099, SHAPE-101
#[test]
fn shape_101_an_excalidraw_file_passes_the_common_set() {
    check_format(&Drawings { name: "a.excalidraw", new: "" });
}

// spec: SHAPE-099, SHAPE-101
#[test]
fn shape_101_a_plugin_drawing_passes_the_common_set() {
    check_format(&Drawings { name: "a.excalidraw.md", new: EMPTY_PLUGIN });
}

// spec: SHAPE-065, SHAPE-083
#[test]
fn shape_083_a_drawing_without_details_has_no_new_key_and_keeps_every_byte() {
    for rig in [Drawings { name: "a.excalidraw", new: "" }, Drawings { name: "a.excalidraw.md", new: EMPTY_PLUGIN }] {
        let mut d = rig.empty();
        let shape = crate::shapes::shape_file("format = 1\nname = \"Box\"\nsource = \"made up\"\n[[ports]]\nid = \"in\"\nkind = \"hdmi\"\ndir = \"in\"\nside = \"left\"\nlabel = \"In\"\n", "demo/box/a".into()).unwrap().shape;
        let placed = PlacedShape { shape, origin: Origin::Vault, version: "1".into(), article: None, maker: None, maker_url: None, link: None, name: None };
        let page = Handle::new(String::new());
        let step = Step { on: d.stamp(), edits: vec![Edit::Place { page, shape: placed, at: Point { x: 0.0, y: 0.0 } }] };
        d.apply_step(&step, &*rig.measure()).unwrap();
        let saved = d.file_text().unwrap();
        assert!(!saved.contains("\"details\"") && !saved.contains("\"object\""), "{saved}");
        let read = open(rig.name, &saved);
        assert_eq!(read.board().pages[0].devices[0].link, None);
        assert_eq!(read.file_text().unwrap(), saved);
    }
}
