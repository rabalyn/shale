//! Editing (EXT-349, EXT-354, EXT-477 to EXT-510): what an edit changes and what it leaves, the way back, and what is refused.

use crate::edit::{Applied, Editor};
use crate::server::{Reader, FORMAT};
use crate::testkit::{compressed_mxfile, drawio_png, drawio_svg, model, mxfile, vertex, FLOWCHART, TWO_PAGES};
use crate::{Diagram, Limits};
use serde_json::{json, Value};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{DiagramEdited, DiagramSaved, EditOp, NewShape, StyleKey};
use test_dir::TestDir;

const LIMITS: Limits = Limits::STANDARD;

struct Open {
    diagram: Diagram,
    editor: Editor,
}

fn open(bytes: &[u8]) -> Open {
    let diagram = Diagram::read(bytes, &LIMITS).unwrap();
    let editor = Editor::new(bytes, &diagram, &LIMITS).unwrap();
    Open { diagram, editor }
}

impl Open {
    fn apply(&mut self, page: usize, ops: &[EditOp]) -> Result<Applied, String> {
        self.editor.apply(&mut self.diagram, page, ops, &LIMITS, &|| false)
    }

    fn save(&self) -> Vec<u8> {
        self.editor.save(None, &LIMITS).unwrap()
    }
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

fn move_one(id: &str, dx: f64, dy: f64) -> EditOp {
    EditOp::Move { ids: vec![id.into()], dx, dy }
}

/// A file with things the add-on does not know: a comment, unknown attributes and elements, an odd layout.
fn odd_file() -> String {
    let cells = format!("<!-- kept -->\n  <custom-thing a='1'/>\n  <mxCell  id='x' value='A' style='rounded=0;html=1;myKey=7' vertex='1' parent='1' future=\"yes\">\n <mxGeometry x=\"1\" y=\"2\" width=\"30\" height=\"40\" as=\"geometry\" extra=\"z\"><unknown/></mxGeometry></mxCell>{}", vertex("y", "B"));
    mxfile(&[("One", model(&cells)), ("Two", model(&vertex("q", "Q")))])
}

// spec: EXT-354
#[test]
fn ext_354_a_save_without_an_edit_gives_the_opened_bytes_and_ignores_the_time() {
    let mut marked = vec![0xEF, 0xBB, 0xBF];
    marked.extend_from_slice(odd_file().as_bytes());
    for bytes in [FLOWCHART.as_bytes().to_vec(), TWO_PAGES.as_bytes().to_vec(), compressed_mxfile(&[("a", model(&vertex("x", "A")))]).into_bytes(), marked] {
        let file = open(&bytes);
        assert_eq!(file.editor.save(Some("2030-01-01T00:00:00.000Z"), &LIMITS).unwrap(), bytes);
    }
}

#[test]
fn ext_478_a_move_changes_the_two_numbers_and_nothing_else() {
    let before = odd_file();
    let mut file = open(before.as_bytes());
    file.apply(0, &[move_one("x", 9.0, 18.0)]).unwrap();
    assert_eq!(text(&file.save()), before.replacen("x=\"1\" y=\"2\" width=\"30\" height=\"40\" as=\"geometry\" extra", "x=\"10\" y=\"20\" width=\"30\" height=\"40\" as=\"geometry\" extra", 1));
}

#[test]
fn ext_478_each_op_changes_its_own_part_only() {
    let before = odd_file();
    let mut file = open(before.as_bytes());
    file.apply(0, &[EditOp::SetText { id: "x".into(), text: "a<b> & \"c\"\nd".into() }]).unwrap();
    file.apply(0, &[EditOp::SetStyle { ids: vec!["x".into()], key: StyleKey::Fill, value: Some("#ff0000".into()) }]).unwrap();
    let after = file.save();
    assert!(text(&after).contains("style='rounded=0;html=1;myKey=7;fillColor=#ff0000' vertex='1' parent='1' future=\"yes\""), "{}", text(&after));
    for kept in ["<!-- kept -->", "<custom-thing a='1'/>", "extra=\"z\"><unknown/></mxGeometry>"] {
        assert!(text(&after).contains(kept), "{kept}");
    }
    let read = Diagram::read(&after, &LIMITS).unwrap();
    assert_eq!(read.pages[0].cells.iter().find(|c| c.id == "x").unwrap().value, "a&lt;b&gt; &amp; \"c\"<br>d");
    // the second page is as it was
    let second = &before[before.find("name=\"Two\"").unwrap()..];
    assert!(text(&after).ends_with(second));
}

#[test]
fn ext_478_resize_insert_connect_and_delete() {
    let mut file = open(mxfile(&[("a", model(&(vertex("x", "A") + &vertex("y", "B"))))]).as_bytes());
    file.apply(0, &[EditOp::Resize { id: "x".into(), dx: 1.0, dy: 0.0, dw: 10.0, dh: -5.0 }]).unwrap();
    file.apply(
        0,
        &[EditOp::Insert { id: "n1".into(), shape: NewShape::Ellipse, x: 5.0, y: 6.0, width: 70.0, height: 30.0, text: "new".into(), layer: None }, EditOp::Connect { id: "n2".into(), source: "x".into(), target: "n1".into(), layer: None }],
    )
    .unwrap();
    let read = Diagram::read(&file.save(), &LIMITS).unwrap();
    let ids: Vec<&str> = read.pages[0].cells.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["1", "x", "y", "n1", "n2"]);
    let x = read.pages[0].cells[1].geometry.clone().unwrap();
    assert_eq!((x.x, x.width, x.height), (2.0, 40.0, 35.0));
    // deleting a shape takes its connectors with it
    let done = file.apply(0, &[EditOp::Delete { ids: vec!["x".into()] }]).unwrap();
    assert_eq!(done.removed, ["x", "n2"]);
    let read = Diagram::read(&file.save(), &LIMITS).unwrap();
    assert_eq!(read.pages[0].cells.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["1", "y", "n1"]);
}

// spec: EXT-349, EXT-478
#[test]
fn ext_349_one_refused_op_refuses_all_of_the_call() {
    let before = odd_file();
    let mut file = open(before.as_bytes());
    for bad in
        [move_one("nothing", 1.0, 1.0), move_one("1", 1.0, 1.0), EditOp::Insert { id: "x".into(), shape: NewShape::Text, x: 0.0, y: 0.0, width: 1.0, height: 1.0, text: String::new(), layer: None }, EditOp::Delete { ids: vec!["1".into()] }]
    {
        assert!(file.apply(0, &[move_one("x", 1.0, 1.0), bad.clone()]).is_err(), "{bad:?}");
        assert_eq!(text(&file.save()), before);
    }
}

#[test]
fn ext_478_a_formatted_label_is_not_overwritten() {
    let mut file = open(FLOWCHART.as_bytes());
    let refused = file.apply(0, &[EditOp::SetText { id: "check".into(), text: "plain".into() }]);
    assert!(refused.unwrap_err().contains("formatting"));
    assert_eq!(text(&file.save()), FLOWCHART);
}

#[test]
fn ext_479_a_page_that_needs_repair_is_shown_but_not_changed() {
    let twice = mxfile(&[("bad", model(&(vertex("x", "A") + &vertex("x", "B")))), ("good", model(&vertex("y", "C")))]);
    let mut file = open(twice.as_bytes());
    assert!(file.apply(0, &[move_one("x", 1.0, 1.0)]).is_err());
    file.apply(1, &[move_one("y", 1.0, 1.0)]).unwrap();
    // with no page that can be changed the file is read-only
    let only = mxfile(&[("bad", model(&(vertex("x", "A") + &vertex("x", "B"))))]);
    assert!(Editor::new(only.as_bytes(), &Diagram::read(only.as_bytes(), &LIMITS).unwrap(), &LIMITS).is_err());
}

// spec: EXT-477, EXT-479
#[test]
fn ext_479_pictures_and_a_document_type_are_read_only() {
    let inner = mxfile(&[("a", model(&vertex("x", "A")))]);
    let doctype = format!("<!DOCTYPE mxfile>{inner}");
    for bytes in [drawio_svg(&inner).into_bytes(), drawio_png(&inner), doctype.into_bytes()] {
        let diagram = Diagram::read(&bytes, &LIMITS).unwrap();
        assert!(Editor::new(&bytes, &diagram, &LIMITS).is_err());
    }
}

#[test]
fn ext_479_a_truncated_or_damaged_file_is_refused_or_kept_as_it_is() {
    let whole = odd_file() + &compressed_mxfile(&[("a", model(&vertex("x", "A")))]);
    for source in [odd_file(), compressed_mxfile(&[("a", model(&vertex("x", "A")))]), whole] {
        for cut in (0..source.len()).step_by(7) {
            let mut bytes = source.as_bytes()[..cut].to_vec();
            for damage in [false, true] {
                if damage {
                    bytes = source.clone().into_bytes();
                    bytes[cut] = bytes[cut].wrapping_add(1);
                }
                let Ok(diagram) = Diagram::read(&bytes, &LIMITS) else { continue };
                let Ok(editor) = Editor::new(&bytes, &diagram, &LIMITS) else { continue };
                assert_eq!(editor.save(Some("now"), &LIMITS).unwrap(), bytes, "cut {cut}");
            }
        }
    }
}

/// A small generator of the same numbers on every run.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (self.0 >> 33) as usize % n.max(1)
    }
}

fn random_op(random: &mut Random, diagram: &Diagram, page: usize, serial: usize) -> EditOp {
    let cells: Vec<String> = diagram.pages[page].cells.iter().filter(|c| !c.is_layer()).map(|c| c.item_id.clone()).collect();
    let pick = |random: &mut Random| cells.get(random.below(cells.len())).cloned().unwrap_or_default();
    let by = |random: &mut Random| random.below(41) as f64 - 20.0 + 0.5;
    match random.below(7) {
        0 => EditOp::Move { ids: vec![pick(random), pick(random)], dx: by(random), dy: by(random) },
        1 => EditOp::Resize { id: pick(random), dx: by(random), dy: 0.0, dw: by(random), dh: by(random) },
        2 => EditOp::SetText { id: pick(random), text: ["", "a & b", "<x>\n\"y\"", "Größe 😀", "]]>\t'"][random.below(5)].into() },
        3 => EditOp::SetStyle { ids: vec![pick(random)], key: [StyleKey::Fill, StyleKey::StrokeWidth, StyleKey::Dashed][random.below(3)], value: [None, Some("1".to_string())][random.below(2)].clone() },
        4 => EditOp::Insert { id: format!("r{serial}"), shape: NewShape::Rounded, x: by(random), y: by(random), width: 40.0, height: 30.0, text: "n".into(), layer: None },
        5 => EditOp::Connect { id: format!("e{serial}"), source: pick(random), target: pick(random), layer: None },
        _ => EditOp::Delete { ids: vec![pick(random)] },
    }
}

/// Random edits, each saved and read again; then every one taken back gives the opened bytes, and made again the edited ones.
fn random_edits(bytes: &[u8], seed: u64) {
    let mut file = open(bytes);
    let mut random = Random(seed);
    let mut done = Vec::new();
    for serial in 0..150 {
        let page = random.below(file.diagram.pages.len());
        let op = random_op(&mut random, &file.diagram, page, serial);
        if op.validate().is_err() {
            continue;
        }
        let Ok(applied) = file.apply(page, std::slice::from_ref(&op)) else { continue };
        let read = Diagram::read(&file.save(), &LIMITS).unwrap_or_else(|e| panic!("seed {seed}, {op:?}: {e}"));
        assert_eq!(read.pages, file.diagram.pages, "seed {seed}, {op:?}");
        done.push((page, applied.inverse));
    }
    assert!(done.len() > 40, "seed {seed}: {} edits", done.len());
    let edited = file.save();
    let mut again = Vec::new();
    for (page, inverse) in done.into_iter().rev() {
        if !inverse.is_empty() {
            again.push((page, file.apply(page, &inverse).unwrap().inverse));
        }
    }
    assert_eq!(file.save(), bytes, "seed {seed}: taking everything back");
    for (page, redo) in again.into_iter().rev() {
        file.apply(page, &redo).unwrap();
    }
    assert_eq!(file.save(), edited, "seed {seed}: making everything again");
}

#[test]
fn ext_510_random_edits_save_read_again_and_go_back_byte_for_byte() {
    let compressed = compressed_mxfile(&[("a", model(&(vertex("x", "A") + &vertex("y", "B")))), ("b", model(&vertex("z", "C")))]);
    for seed in 0..6 {
        random_edits(FLOWCHART.as_bytes(), seed);
        random_edits(compressed.as_bytes(), seed);
        random_edits(odd_file().as_bytes(), seed);
    }
}

#[test]
fn ext_510_a_compressed_page_that_was_not_changed_keeps_its_packed_text() {
    // (packed with another level than the add-on uses)
    let packed = |m: &str| {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(miniz_oxide::deflate::compress_to_vec(crate::testkit::encode_uri_component(m).as_bytes(), 1))
    };
    let other = packed(&model(&vertex("z", &"C".repeat(200))));
    let before = format!("<mxfile><diagram id=\"a\">{}</diagram><diagram id=\"b\">\n  {other}\n </diagram></mxfile>", packed(&model(&vertex("x", "A"))));
    let mut file = open(before.as_bytes());
    file.apply(0, &[move_one("x", 1.0, 1.0)]).unwrap();
    let after = file.save();
    assert!(text(&after).ends_with(&format!("<diagram id=\"b\">\n  {other}\n </diagram></mxfile>")));
    assert_eq!(Diagram::read(&after, &LIMITS).unwrap().pages, file.diagram.pages);
}

#[test]
fn ext_350_the_time_of_the_host_goes_into_modified_once_something_changed() {
    let mut file = open(FLOWCHART.as_bytes());
    file.apply(0, &[move_one("lane", 1.0, 0.0)]).unwrap();
    let saved = file.editor.save(Some("2030-01-02T03:04:05.000Z"), &LIMITS).unwrap();
    assert!(text(&saved).contains("modified=\"2030-01-02T03:04:05.000Z\""));
}

#[test]
fn ext_477_the_helper_edits_only_when_asked_and_writes_only_new_files() {
    let dir = TestDir::new("drawio-edit");
    let (input, output) = (dir.join("in"), dir.join("out"));
    std::fs::create_dir_all(&input).unwrap();
    std::fs::create_dir_all(&output).unwrap();
    let before = mxfile(&[("a", model(&vertex("x", "A")))]);
    std::fs::write(input.join("a.drawio"), &before).unwrap();
    let reader = Reader::default();
    let open = |editing: bool| reader.open(json!({"session": "s", "format": FORMAT, "in_dir": input.to_str().unwrap(), "file": "a.drawio", "out_dir": output.to_str().unwrap(), "editing": editing}), &|| false).unwrap();
    let edit = |revision: u64| json!({"session": "s", "revision": revision, "page": "p1", "ops": [{"op": "move", "ids": ["x"], "dx": 1.0, "dy": 0.0}]});
    assert!(open(false)["read_only"].is_string());
    assert!(reader.edit(edit(0), &|| false).is_err());
    assert_eq!(open(true)["read_only"], Value::Null);
    let page = json!({"session": "s", "page": "p1"});
    let first = reader.page(page.clone(), &|| false).unwrap();
    let edited: DiagramEdited = serde_json::from_value(reader.edit(edit(0), &|| false).unwrap()).unwrap();
    assert_eq!(edited.revision, 1);
    assert!(reader.edit(edit(0), &|| false).is_err(), "an edit of an old revision");
    assert_ne!(reader.page(page, &|| false).unwrap()["file"], first["file"]);
    assert!(reader.save(json!({"session": "s", "revision": 0})).is_err(), "a save of an old revision");
    let saved: DiagramSaved = serde_json::from_value(reader.save(json!({"session": "s", "revision": 1})).unwrap()).unwrap();
    let written = std::fs::read(output.join(&saved.file)).unwrap();
    assert_eq!(written.len() as u64, saved.bytes);
    assert_eq!(text(&written), before.replace(" x=\"1\"", " x=\"2\""));
    assert_eq!(std::fs::read(input.join("a.drawio")).unwrap(), before.as_bytes(), "the file that was read is as it was");
}

/// A page with a box per thing a file can lock, and a locked and a hidden layer.
fn locked_file() -> String {
    let one = |id: &str, style: &str, parent: &str| format!("<mxCell id=\"{id}\" value=\"{id}\" style=\"{style}\" vertex=\"1\" parent=\"{parent}\"><mxGeometry x=\"1\" y=\"2\" width=\"30\" height=\"20\" as=\"geometry\"/></mxCell>");
    let cells = [one("noedit", "editable=0;", "1"), one("nomove", "movable=0;", "1"), one("nosize", "resizable=0;", "1"), one("nodel", "deletable=0;", "1"), one("own", "locked=1;", "1"), one("free", "", "1")].concat();
    let layers = "<mxCell id=\"L\" style=\"locked=1;\" parent=\"0\"/><mxCell id=\"H\" visible=\"0\" parent=\"0\"/>";
    mxfile(&[("a", model(&(cells + layers + &one("inlocked", "", "L"))))])
}

fn set_text(id: &str) -> EditOp {
    EditOp::SetText { id: id.into(), text: "changed".into() }
}

// spec: EXT-511
#[test]
fn ext_511_what_the_file_locks_is_refused_and_the_rest_is_changed() {
    let before = locked_file();
    let mut file = open(before.as_bytes());
    let style = |id: &str| EditOp::SetStyle { ids: vec![id.into()], key: StyleKey::Fill, value: Some("#ff0000".into()) };
    let resize = |id: &str| EditOp::Resize { id: id.into(), dx: 0.0, dy: 0.0, dw: 1.0, dh: 0.0 };
    let delete = |id: &str| EditOp::Delete { ids: vec![id.into()] };
    let mut refused = vec![set_text("noedit"), move_one("nomove", 1.0, 0.0), resize("nosize"), delete("nodel")];
    for id in ["own", "inlocked"] {
        refused.extend([set_text(id), move_one(id, 1.0, 0.0), resize(id), style(id), delete(id), EditOp::Connect { id: "c".into(), source: "free".into(), target: id.into(), layer: None }]);
    }
    for op in refused {
        // break: the `check_fixed` call of `parts`, the `removal` check of `delete`
        assert!(file.apply(0, std::slice::from_ref(&op)).is_err(), "{op:?}");
    }
    assert_eq!(text(&file.save()), before);
    for op in [move_one("noedit", 1.0, 0.0), set_text("nomove"), style("nosize"), move_one("nodel", 1.0, 0.0), delete("free")] {
        file.apply(0, std::slice::from_ref(&op)).unwrap_or_else(|e| panic!("{op:?}: {e}"));
    }
}

// spec: EXT-511
#[test]
fn ext_511_a_new_shape_goes_to_a_layer_that_is_seen_and_not_locked() {
    let locked_first = "<mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"L\" style=\"locked=1;\" parent=\"0\"/><mxCell id=\"H\" visible=\"0\" parent=\"0\"/><mxCell id=\"2\" parent=\"0\"/></root></mxGraphModel>".to_string();
    let insert = |layer: Option<&str>| EditOp::Insert { id: "n".into(), shape: NewShape::Rectangle, x: 0.0, y: 0.0, width: 10.0, height: 10.0, text: String::new(), layer: layer.map(str::to_string) };
    let mut file = open(mxfile(&[("a", locked_first.clone())]).as_bytes());
    file.apply(0, &[insert(None)]).unwrap();
    // break: the `visible && open` condition of `new_layer`
    assert!(text(&file.save()).contains("parent=\"2\"><mxGeometry"), "{}", text(&file.save()));
    let mut file = open(mxfile(&[("a", locked_first)]).as_bytes());
    assert!(file.apply(0, &[insert(Some("L"))]).is_err());
    let all_locked = mxfile(&[("a", "<mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"L\" style=\"locked=1;\" parent=\"0\"/></root></mxGraphModel>".to_string())]);
    assert!(open(all_locked.as_bytes()).apply(0, &[insert(None)]).is_err());
}

// spec: EXT-511
#[test]
fn ext_511_a_label_that_is_shown_cut_is_not_given_another_text() {
    let long = "x".repeat(LIMITS.text_chars.min(shale_source_protocol::MAX_TEXT_CHARS) + 1);
    let mut file = open(mxfile(&[("a", model(&(vertex("long", &long) + &vertex("short", "s"))))]).as_bytes());
    // break: `|| cut` in `fixed`
    assert!(file.apply(0, &[set_text("long")]).is_err());
    file.apply(0, &[set_text("short")]).unwrap();
}

// spec: EXT-512
#[test]
fn ext_512_a_file_that_names_another_encoding_is_not_changed() {
    let body = mxfile(&[("a", model(&vertex("x", "A")))]);
    let with = |declaration: &str| format!("{declaration}\n{body}").into_bytes();
    let editable = |bytes: &[u8]| Editor::new(bytes, &Diagram::read(bytes, &LIMITS).unwrap(), &LIMITS).is_ok();
    // break: the `utf8_declared` check of `Editor::new`
    assert!(!editable(&with("<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>")));
    assert!(!editable(&with("<?xml version='1.0' encoding = 'windows-1252' ?>")));
    for named in ["<?xml version=\"1.0\"?>", "<?xml version=\"1.0\" encoding=\"utf-8\"?>", "<?xml version=\"1.0\" encoding='UTF-8' standalone=\"no\"?>"] {
        assert!(editable(&with(named)), "{named}");
    }
}

// spec: EXT-353, EXT-355
#[test]
fn ext_353_taking_an_insert_back_reports_the_cell_as_removed() {
    let mut file = open(mxfile(&[("a", model(&vertex("x", "A")))]).as_bytes());
    let insert = EditOp::Insert { id: "n".into(), shape: NewShape::Rectangle, x: 0.0, y: 0.0, width: 10.0, height: 10.0, text: String::new(), layer: None };
    let done = file.apply(0, &[insert]).unwrap();
    // break: `removed` of `Editor::apply` taken from the deletes only
    assert_eq!(file.apply(0, &done.inverse).unwrap().removed, ["n"]);
}
