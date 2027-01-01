//! Update shapes in an Excalidraw drawing (SHAPE-017, SHAPE-115 to SHAPE-118): the elements keep their ids and everything a person or
//! another program put on them, new parts join the device, cables follow their dots, and one undo gives the file back.

use super::board::{read_label, write_label};
use super::shape_insert::SetRef;
use super::*;
use crate::draw_editor::Document;
use crate::shapes::board::Handle;
use crate::shapes::board_file::{BoardFile, Edit, PlacedShape, Point, Refused, Step};
use crate::shapes::label::{Label, TextLabel};
use crate::shapes::update::{plan, Choice, Difference, Now};
use crate::shapes::{shape_file, Origin, Shape};

const PORTS: [(&str, &str, &str); 3] = [("in", "left", "Input"), ("out", "right", "Output"), ("lan", "bottom", "LAN")];

fn shape(ports: &[(&str, &str, &str)]) -> Shape {
    let ports: String = ports.iter().map(|(id, side, label)| format!("[[ports]]\nid = \"{id}\"\nkind = \"hdmi\"\ndir = \"both\"\nside = \"{side}\"\nlabel = \"{label}\"\n")).collect();
    let text = format!("format = 1\nname = \"Made Up Box\"\nurl = \"https://example.com/box\"\n{ports}");
    shape_file(&text, "made/up/box".into()).unwrap().shape
}

/// The shape later: a port above the output, so that the output moves down.
fn later() -> Shape {
    shape(&[PORTS[0], ("aux", "right", "Aux"), PORTS[1], PORTS[2]])
}

fn ctx() -> egui::Context {
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut out = ctx.run_ui(Default::default(), |_| {});
    out.textures_delta.clear();
    ctx
}

/// A drawing with `count` devices of the first shape.
fn drawing(ctx: &egui::Context, count: usize) -> DrawingDoc {
    let mut d = DrawingDoc::new(PathBuf::from("a.excalidraw"), "");
    let origin = Origin::Vault;
    for n in 0..count {
        d.insert_shape(ctx, &shape(&PORTS), &SetRef { origin: &origin, version: "1" }, None, Pos2::new(900.0 * n as f32, 0.0)).unwrap();
    }
    d
}

fn devices(d: &DrawingDoc) -> Vec<Handle> {
    d.board().pages[0].devices.iter().map(|d| d.handle.clone()).collect()
}

fn edit(device: &Handle, shape: Shape) -> Edit {
    let shape = PlacedShape { shape, origin: Origin::Vault, version: "2".into(), article: None, maker: None, maker_url: None, link: None, name: None };
    Edit::Update { device: device.clone(), shape, choice: Choice { picture: true, new_ports: true } }
}

fn apply(d: &mut DrawingDoc, ctx: &egui::Context, edits: Vec<Edit>) -> Result<(), Refused> {
    let measure = Document::measure(d, ctx);
    d.apply_step(&Step { on: d.stamp(), edits }, &*measure)
}

fn update_to(d: &mut DrawingDoc, ctx: &egui::Context, shape: Shape) {
    let device = devices(d)[0].clone();
    apply(d, ctx, vec![edit(&device, shape)]).unwrap();
}

fn update(d: &mut DrawingDoc, ctx: &egui::Context, device: &Handle) {
    apply(d, ctx, vec![edit(device, later())]).unwrap();
}

fn find(d: &DrawingDoc, wanted: impl Fn(&Label) -> bool) -> usize {
    d.scene.elements.iter().position(|e| !e.is_deleted && read_label(e).is_some_and(|l| wanted(&l))).unwrap()
}

fn dot(d: &DrawingDoc, port: &str) -> usize {
    find(d, |l| matches!(l, Label::Port(p) if p.port == port))
}

fn text_of(d: &DrawingDoc, port: &str) -> usize {
    find(d, |l| matches!(l, Label::Text(TextLabel::Port { port: p, .. }) if p == port))
}

fn body(d: &DrawingDoc) -> usize {
    find(d, |l| matches!(l, Label::Device(_)))
}

fn centre(d: &DrawingDoc, key: usize) -> Pos2 {
    d.scene.elements[key].bounds().center()
}

/// An arrow that ends on the dot of `port`, as the editor binds one.
fn cable(d: &mut DrawingDoc, port: &str) -> String {
    let target = dot(d, port);
    let (to, id) = (centre(d, target), d.scene.elements[target].id.clone());
    let mut arrow = d.new_element("arrow", to + Vec2::new(300.0, 0.0));
    set_abs_points(&mut arrow, &[to + Vec2::new(300.0, 0.0), to]);
    arrow.extra.insert("endBinding".into(), json!({"elementId": id, "focus": 0.0, "gap": 0.0, "fixedPoint": [0.5, 0.5]}));
    let arrow_id = arrow.id.clone();
    d.scene.elements[target].extra.insert("boundElements".into(), json!([{"id": arrow_id, "type": "arrow"}]));
    d.scene.elements.push(arrow);
    arrow_id
}

fn element<'a>(d: &'a DrawingDoc, id: &str) -> &'a Element {
    d.scene.elements.iter().find(|e| e.id == id).unwrap()
}

// spec: SHAPE-115, SHAPE-116
#[test]
fn shape_116_an_update_keeps_ids_cables_and_what_others_put_on_the_elements() {
    let ctx = ctx();
    let mut d = drawing(&ctx, 1);
    let (b, out, name) = (body(&d), dot(&d, "out"), find(&d, |l| matches!(l, Label::Text(TextLabel::Name))));
    // a person's doing and another program's
    d.scene.elements[b].extra.insert("link".into(), json!("https://example.com/mine"));
    d.scene.elements[b].extra.insert("keptByNobody".into(), json!({"a": [1, 2]}));
    d.scene.elements[b].stroke_color = "#e03131".into();
    d.scene.elements[b].stroke_style = "dashed".into();
    d.scene.elements[b].extra.get_mut("customData").unwrap()["shale"]["later"] = json!("kept");
    d.scene.elements[b].extra.get_mut("customData").unwrap()["other"] = json!(7);
    d.scene.elements[name].text = Some("Rack 1".into());
    d.scene.elements[name].extra.insert("originalText".into(), json!("Rack 1"));
    let group = d.scene.elements[b].extra["groupIds"][0].clone();
    let mut own = d.new_element("diamond", Pos2::new(10.0, 10.0));
    own.extra.insert("groupIds".into(), json!([group]));
    let own_id = own.id.clone();
    d.scene.elements.push(own);
    let arrow = cable(&mut d, "out");
    let ids: Vec<String> = d.scene.elements.iter().map(|e| e.id.clone()).collect();
    let out_id = d.scene.elements[out].id.clone();
    let (own_before, was) = (element(&d, &own_id).clone(), element(&d, &out_id).bounds());
    let before = d.file_text().unwrap();

    let device = devices(&d)[0].clone();
    update(&mut d, &ctx, &device);

    assert!(ids.iter().all(|id| d.scene.elements.iter().any(|e| &e.id == id && !e.is_deleted)), "no element is lost");
    let body = &d.scene.elements[body(&d)];
    assert_eq!((body.extra["link"].as_str(), body.stroke_color.as_str(), body.stroke_style.as_str()), (Some("https://example.com/mine"), "#e03131", "dashed"));
    assert_eq!(body.extra["keptByNobody"], json!({"a": [1, 2]}));
    assert_eq!((&body.extra["customData"]["shale"]["later"], &body.extra["customData"]["other"]), (&json!("kept"), &json!(7)));
    assert_eq!(d.scene.elements[find(&d, |l| matches!(l, Label::Text(TextLabel::Name)))].text.as_deref(), Some("Rack 1"));
    assert_eq!(element(&d, &own_id), &own_before, "what a person added is not touched");
    let moved = element(&d, &out_id).bounds();
    assert!(moved.center().y > was.center().y, "the output moved down");
    let arrow = element(&d, &arrow);
    let end = arrow.points.last().map(|p| Pos2::new((arrow.x + p[0]) as f32, (arrow.y + p[1]) as f32)).unwrap();
    assert!(moved.expand(2.0).contains(end), "the cable followed: {end:?} {moved:?}");
    assert_eq!(arrow.extra["endBinding"]["elementId"], json!(out_id));

    let again = d.file_text().unwrap();
    let device = devices(&d)[0].clone();
    update(&mut d, &ctx, &device);
    assert_eq!(d.file_text().unwrap(), again, "a second update writes nothing");
    d.undo();
    assert_eq!(d.file_text().unwrap(), before);
    d.redo();
    assert_eq!(d.file_text().unwrap(), again, "redo brings the update back");
}

// spec: SHAPE-117
#[test]
fn shape_117_the_moved_ports_with_a_cable_are_counted_from_the_drawing() {
    let ctx = ctx();
    let mut d = drawing(&ctx, 1);
    cable(&mut d, "out");
    let file = d.parts_of(&devices(&d)).remove(0).unwrap();
    let cabled = |id: &str| file.ports.iter().find(|p| p.id == id).and_then(|p| p.dot.as_ref()).unwrap().cabled;
    assert_eq!((cabled("in"), cabled("out"), cabled("lan")), (false, true, false));
    let (next, measure) = (later(), Document::measure(&d, &ctx));
    let now = Now { shape: &next, version: "2", maker: None, maker_url: None, measure: &*measure };
    let planned = plan(&file, &now, Choice { picture: true, new_ports: true }).unwrap();
    assert!(planned.differences.iter().any(|d| matches!(d, Difference::PortsMoved { cabled: 1, .. })), "{:?}", planned.differences);
}

// spec: SHAPE-116
#[test]
fn shape_116_new_parts_join_the_groups_the_lock_and_the_frame_of_the_body_after_the_group() {
    let ctx = ctx();
    let mut d = drawing(&ctx, 1);
    let b = body(&d);
    let inner = d.scene.elements[b].extra["groupIds"][0].clone();
    let count = d.scene.elements.len();
    for e in &mut d.scene.elements {
        e.extra.insert("groupIds".into(), json!([inner, "outer"]));
        e.extra.insert("locked".into(), json!(true));
        e.extra.insert("frameId".into(), json!("frame-1"));
    }
    d.scene.elements[b].opacity = 60.0;
    let behind = d.new_element("rectangle", Pos2::new(-500.0, -500.0));
    let behind_id = behind.id.clone();
    d.scene.elements.push(behind);
    let ink = d.scene.elements[b].stroke_color.clone();

    let device = devices(&d)[0].clone();
    update(&mut d, &ctx, &device);

    let new: Vec<&Element> = [dot(&d, "aux"), text_of(&d, "aux")].iter().map(|&k| &d.scene.elements[k]).collect();
    for e in &new {
        assert_eq!((&e.extra["groupIds"], &e.extra["frameId"], &e.extra["locked"], e.opacity), (&json!([inner, "outer"]), &json!("frame-1"), &json!(true), 60.0));
    }
    assert_eq!(new[0].stroke_color, ink);
    assert!(d.scene.elements.len() > count);
    assert_eq!(d.scene.elements.last().map(|e| e.id.as_str()), Some(behind_id.as_str()), "what was in front stays in front");
}

// spec: SHAPE-115, SHAPE-118
#[test]
fn shape_115_a_device_with_a_broken_label_is_refused_and_nothing_is_written() {
    let ctx = ctx();
    let second_dot = |d: &mut DrawingDoc| {
        let out = dot(d, "out");
        let mut second = d.scene.elements[out].clone();
        second.id = "second".into();
        write_label(&mut second, &read_label(&d.scene.elements[out]).unwrap());
        d.scene.elements.push(second);
    };
    // a map of Shale that says no part: which part of the device this was cannot be told
    let unreadable = |d: &mut DrawingDoc| {
        let out = dot(d, "out");
        let e = &mut d.scene.elements[out];
        e.extra.insert("customData".into(), json!({"shale": {"part": "no such part"}}));
        assert!(read_label(e).is_none());
    };
    let nothing = |_: &mut DrawingDoc| {};
    type Spoil<'a> = &'a dyn Fn(&mut DrawingDoc);
    let cases: [(&str, Spoil, bool); 3] = [("whole", &nothing, true), ("two dots of one port", &second_dot, false), ("an unreadable label", &unreadable, false)];
    for (what, spoil, goes) in cases {
        let mut d = drawing(&ctx, 1);
        spoil(&mut d);
        d.changed();
        let before = d.file_text().unwrap();
        let device = devices(&d)[0].clone();
        let edit = edit(&device, later());
        assert_eq!(apply(&mut d, &ctx, vec![edit]).is_ok(), goes, "{what}");
        assert_eq!(d.file_text().unwrap() == before, !goes, "{what}");
    }
}

// spec: SHAPE-101
#[test]
fn shape_101_the_parts_of_many_devices_are_read_in_one_reading() {
    let ctx = ctx();
    let d = drawing(&ctx, 200);
    let handles = devices(&d);
    let reads = d.reads.get();
    let found = d.parts_of(&handles);
    assert_eq!(found.iter().flatten().count(), 200);
    assert!(found.iter().flatten().all(|f| f.ports.len() == 3 && f.name.is_some() && f.others.is_empty()));
    assert_eq!(d.reads.get(), reads, "the reading of the board is used again");
}

/// Moves every element of the drawing, as a person who moves all of it.
fn shift(d: &mut DrawingDoc, by: [f64; 2]) {
    for e in &mut d.scene.elements {
        (e.x, e.y) = (e.x + by[0], e.y + by[1]);
    }
    d.changed();
}

// spec: SHAPE-116
#[test]
fn shape_116_what_does_not_move_keeps_its_numbers_near_and_far_from_the_origin() {
    let ctx = ctx();
    let mut offsets = Vec::new();
    for by in [[100.1, 7.3], [3_000_000.3, -3_000_000.7]] {
        let mut d = drawing(&ctx, 1);
        shift(&mut d, by);
        let out = dot(&d, "out");
        // places as another program leaves them: finer than the numbers the plan counts with
        d.scene.elements[out].x += 0.000_001_3;
        d.scene.elements[out].width += 0.000_000_17;
        d.changed();
        let before: Vec<Element> = d.scene.elements.clone();
        let kept = [dot(&d, "in"), text_of(&d, "in"), find(&d, |l| matches!(l, Label::Text(TextLabel::Name)))];
        update_to(&mut d, &ctx, later());
        for k in kept {
            assert_eq!(d.scene.elements[k], before[k], "at {by:?}");
        }
        let (now, was) = (&d.scene.elements[out], &before[out]);
        assert_eq!((now.width, now.height, now.x), (was.width, was.height, was.x), "a moved dot keeps its size, at {by:?}");
        assert!(now.y > was.y);
        let body = &d.scene.elements[body(&d)];
        assert_eq!((body.x, body.y), (before[0].x, before[0].y));
        let aux = &d.scene.elements[dot(&d, "aux")];
        offsets.push([aux.x - body.x, aux.y - body.y, now.y - body.y]);
    }
    let same = offsets[0].iter().zip(offsets[1]).all(|(a, b)| (a - b).abs() < 1e-3);
    assert!(same, "the same places near and far: {offsets:?}");
}

// spec: SHAPE-116
#[test]
fn shape_116_a_port_that_is_gone_keeps_its_dot_text_and_cable_as_they_are() {
    let ctx = ctx();
    let mut d = drawing(&ctx, 1);
    let arrow = cable(&mut d, "out");
    let (out, words) = (dot(&d, "out"), text_of(&d, "out"));
    let before = [d.scene.elements[out].clone(), d.scene.elements[words].clone(), element(&d, &arrow).clone()];
    update_to(&mut d, &ctx, shape(&[PORTS[0], PORTS[2]]));
    let after = [d.scene.elements[out].clone(), d.scene.elements[words].clone(), element(&d, &arrow).clone()];
    assert_eq!(after, before);
}

// spec: SHAPE-116
#[test]
fn shape_116_a_cable_that_moved_has_a_new_version_and_its_text_goes_with_it() {
    let ctx = ctx();
    let mut d = drawing(&ctx, 1);
    let arrow = cable(&mut d, "out");
    let at = label_center(element(&d, &arrow));
    let mut on = d.new_element("text", at - Vec2::new(5.0, 5.0));
    (on.width, on.height) = (10.0, 10.0);
    on.extra.insert("containerId".into(), json!(arrow));
    let on_id = on.id.clone();
    d.scene.elements.push(on);
    let (was, text) = (element(&d, &arrow).clone(), element(&d, &on_id).clone());
    update_to(&mut d, &ctx, later());
    let (now, moved) = (element(&d, &arrow), element(&d, &on_id));
    assert!(now.points != was.points || (now.x, now.y) != (was.x, was.y));
    assert!(now.version > was.version);
    assert!(moved.y > text.y && moved.version > text.version);
}

// spec: SHAPE-116, SHAPE-117
#[test]
fn shape_117_a_box_that_grows_in_a_frame_leaves_the_frame_and_puts_its_new_parts_into_it() {
    let ctx = ctx();
    let mut d = drawing(&ctx, 1);
    let mut frame = d.new_element("frame", Pos2::new(-200.0, -200.0));
    (frame.width, frame.height) = (600.0, 400.0);
    let frame_id = frame.id.clone();
    for e in &mut d.scene.elements {
        e.extra.insert("frameId".into(), json!(frame_id));
    }
    d.scene.elements.push(frame);
    let (was_frame, was) = (element(&d, &frame_id).clone(), d.scene.elements[body(&d)].height);
    let more: Vec<(&str, &str, &str)> = ["a", "b", "c", "e", "f", "g"].iter().map(|id| (*id, "right", *id)).collect();
    update_to(&mut d, &ctx, shape(&[&PORTS[..], &more].concat()));
    assert!(d.scene.elements[body(&d)].height > was);
    assert_eq!(element(&d, &frame_id), &was_frame);
    assert_eq!(d.scene.elements[dot(&d, "g")].extra["frameId"], json!(frame_id));
}

// spec: SHAPE-116
#[test]
fn shape_116_an_update_of_a_note_leaves_its_text_as_it_was() {
    let ctx = ctx();
    let note = "---\n\nexcalidraw-plugin: parsed\ntags: [excalidraw]\n\n---\nMy own words about the rack.\n\n# Excalidraw Data\n\n## Text Elements\n%%\n## Drawing\n```json\n{\"type\":\"excalidraw\",\"version\":2,\"source\":\"\",\"elements\":[],\"appState\":{},\"files\":{}}\n```\n%%\n";
    let mut d = DrawingDoc::new(PathBuf::from("a.excalidraw.md"), note);
    d.insert_shape(&ctx, &shape(&PORTS), &SetRef { origin: &Origin::Vault, version: "1" }, None, Pos2::ZERO).unwrap();
    let mine = |text: &str| text.split("# Excalidraw Data").next().unwrap().to_string();
    let placed = d.file_text().unwrap();
    update_to(&mut d, &ctx, later());
    let updated = d.file_text().unwrap();
    assert_eq!(mine(&updated), mine(&placed));
    assert!(mine(&updated).contains("My own words about the rack."));
    let again = DrawingDoc::new(PathBuf::from("a.excalidraw.md"), &updated);
    assert_eq!(again.board().pages[0].devices[0].ports.len(), 4);
}

/// An Obsidian plugin note with one device, and in it the output's text with this `rawText` (none: the shown words, as the plugin
/// gives every text when it saves).
fn saved_by_the_plugin(ctx: &egui::Context, raw: Option<&str>) -> String {
    let note = "---\n\nexcalidraw-plugin: parsed\ntags: [excalidraw]\n\n---\n# Excalidraw Data\n\n## Text Elements\n%%\n## Drawing\n```json\n{\"type\":\"excalidraw\",\"version\":2,\"source\":\"\",\"elements\":[],\"appState\":{},\"files\":{}}\n```\n%%\n";
    let mut d = DrawingDoc::new(PathBuf::from("a.excalidraw.md"), note);
    d.insert_shape(ctx, &shape(&PORTS), &SetRef { origin: &Origin::Vault, version: "1" }, None, Pos2::ZERO).unwrap();
    let out = text_of(&d, "out");
    for (key, e) in d.scene.elements.iter_mut().enumerate().filter(|(_, e)| e.kind == "text") {
        let shown = e.text.clone().unwrap();
        let raw = raw.filter(|_| key == out).unwrap_or(&shown);
        e.extra.insert("rawText".into(), json!(raw));
        e.extra.insert("originalText".into(), json!(shown));
    }
    d.changed();
    d.file_text().unwrap()
}

/// The shape later: the output has another name.
fn renamed() -> Shape {
    shape(&[PORTS[0], ("out", "right", "Monitor"), PORTS[2]])
}

/// What `## Text Elements` says, and the `text`, `originalText` and `rawText` of the output's text.
fn output_text(file: &str) -> (String, [Value; 3]) {
    let d = DrawingDoc::new(PathBuf::from("a.excalidraw.md"), file);
    let e = &d.scene.elements[text_of(&d, "out")];
    let section = file.split("## Text Elements").nth(1).and_then(|rest| rest.split("## Drawing").next()).unwrap();
    let line = section.split("\n\n").find_map(|entry| entry.trim().strip_suffix(&format!(" ^{}", e.id))).unwrap();
    (line.to_string(), [json!(e.text), e.extra["originalText"].clone(), e.extra["rawText"].clone()])
}

// spec: SHAPE-115
// the break: `rawText` keeps the old name, so `## Text Elements`, which the plugin takes, says another one than the drawing data
#[test]
fn shape_115_a_renamed_port_has_its_new_name_everywhere_in_a_note_the_plugin_saved() {
    let ctx = ctx();
    let placed = saved_by_the_plugin(&ctx, None);
    let (was, _) = output_text(&placed);
    assert!(was.starts_with("Output"), "{was}");
    let mut d = DrawingDoc::new(PathBuf::from("a.excalidraw.md"), &placed);
    update_to(&mut d, &ctx, renamed());
    let updated = d.file_text().unwrap();
    let (line, fields) = output_text(&updated);
    assert_eq!(line, was.replace("Output", "Monitor"));
    assert_eq!(fields, [json!(line), json!(line), json!(line)]);
    let again = DrawingDoc::new(PathBuf::from("a.excalidraw.md"), &updated).file_text().unwrap();
    assert_eq!(output_text(&again), (line, fields));
}

// spec: SHAPE-115
// the break: the empty `rawText` of an export of the plugin counts as words a person wrote, and no text is updated
#[test]
fn shape_115_an_empty_raw_text_counts_as_none() {
    let ctx = ctx();
    let mut d = drawing(&ctx, 1);
    for e in d.scene.elements.iter_mut().filter(|e| e.kind == "text") {
        e.extra.insert("rawText".into(), json!(""));
        e.extra.insert("originalText".into(), json!(e.text));
    }
    d.changed();
    update_to(&mut d, &ctx, renamed());
    let e = &d.scene.elements[text_of(&d, "out")];
    let new = e.text.clone().unwrap();
    assert!(new.starts_with("Monitor"), "{new}");
    assert_eq!((&e.extra["originalText"], &e.extra["rawText"]), (&json!(new), &json!("")));
}

// spec: SHAPE-115
// the break: the shown words are taken for the text, so a link a person made of it is written over and the preview does not say "kept"
#[test]
fn shape_115_a_link_a_person_made_of_a_port_text_stays_and_the_preview_says_so() {
    let ctx = ctx();
    let link = "[[eth0]]";
    let placed = saved_by_the_plugin(&ctx, Some(link));
    let mut d = DrawingDoc::new(PathBuf::from("a.excalidraw.md"), &placed);
    let (line, fields) = output_text(&placed);
    assert_eq!(line, link);

    let file = d.parts_of(&devices(&d)).remove(0).unwrap();
    let (next, measure) = (renamed(), Document::measure(&d, &ctx));
    let now = Now { shape: &next, version: "2", maker: None, maker_url: None, measure: &*measure };
    let planned = plan(&file, &now, Choice { picture: true, new_ports: true }).unwrap();
    assert!(planned.differences.contains(&Difference::TextKept(link.to_string())), "{:?}", planned.differences);

    update_to(&mut d, &ctx, renamed());
    assert_eq!(output_text(&d.file_text().unwrap()), (line, fields));
}

// spec: SHAPE-118
#[test]
fn shape_118_a_file_changed_outside_after_the_preview_takes_no_update() {
    let ctx = ctx();
    let d = drawing(&ctx, 1);
    let step = Step { on: d.stamp(), edits: vec![edit(&devices(&d)[0], later())] };
    let written = d.file_text().unwrap();
    // the other program's file, read anew as the window reads it
    let mut theirs = DrawingDoc::new(PathBuf::from("a.excalidraw"), &written);
    let before = theirs.file_text().unwrap();
    let measure = Document::measure(&theirs, &ctx);
    assert_eq!(theirs.apply_step(&step, &*measure), Err(Refused::Changed));
    assert_eq!(theirs.file_text().unwrap(), before);
}

// spec: SHAPE-118
#[test]
fn shape_118_typed_text_is_its_own_undo_step_before_an_update_and_when_it_is_refused() {
    let ctx = ctx();
    for closed_first in [true, false] {
        let mut d = drawing(&ctx, 1);
        let name = find(&d, |l| matches!(l, Label::Text(TextLabel::Name)));
        let (id, original) = (d.scene.elements[name].id.clone(), d.file_text().unwrap());
        d.start_text(Pos2::ZERO, Some(id));
        d.type_in_box_for_test("Rack 9");
        if closed_first {
            d.put_typed_text_in_scene();
            d.drop_box();
            let typed = d.file_text().unwrap();
            update_to(&mut d, &ctx, later());
            d.undo();
            assert_eq!(d.file_text().unwrap(), typed, "the first undo takes the update back");
        } else {
            let device = devices(&d)[0].clone();
            assert_eq!(apply(&mut d, &ctx, vec![edit(&device, later())]), Err(Refused::Changed));
            assert_eq!(d.scene.elements[name].text.as_deref(), Some("Rack 9"), "what was typed is not lost");
        }
        d.undo();
        assert_eq!(d.file_text().unwrap(), original);
    }
}

// spec: SHAPE-116
#[test]
fn shape_116_two_updates_and_a_new_device_in_one_step_keep_each_part_with_its_own() {
    let ctx = ctx();
    let mut d = drawing(&ctx, 2);
    let (first, second): (Vec<Element>, Vec<Element>) = {
        let half = d.scene.elements.len() / 2;
        (d.scene.elements[..half].to_vec(), d.scene.elements[half..].to_vec())
    };
    // the two devices lie between each other; the second one ends with its body
    let mut mixed: Vec<Element> = first[..first.len() - 1].to_vec();
    for (n, e) in second[1..].iter().enumerate() {
        mixed.insert(2 * n + 1, e.clone());
    }
    mixed.push(first[first.len() - 1].clone());
    mixed.push(second[0].clone());
    d.scene.elements = mixed;
    d.changed();
    let old: Vec<String> = d.scene.elements.iter().map(|e| e.id.clone()).collect();
    let handles = devices(&d);
    let page = d.board().pages[0].handle.clone();
    let shape_now = PlacedShape { shape: later(), origin: Origin::Vault, version: "2".into(), article: None, maker: None, maker_url: None, link: None, name: None };
    let place = Edit::Place { page, shape: shape_now, at: Point { x: 0.0, y: 2000.0 } };
    apply(&mut d, &ctx, vec![edit(&handles[0], later()), place, edit(&handles[1], later())]).unwrap();
    let after = devices(&d);
    assert_eq!(after.len(), 3);
    assert!(d.board().pages[0].devices.iter().all(|x| x.ports.len() == 4));
    assert_eq!(d.scene.elements.iter().filter(|e| old.contains(&e.id)).map(|e| e.id.clone()).collect::<Vec<_>>(), old, "the order stays");
    let at = |id: &str| d.scene.elements.iter().position(|e| e.id == id).unwrap();
    for handle in &handles {
        let group = &d.scene.elements[at(handle.raw())].extra["groupIds"];
        let last_old = old.iter().filter(|id| &d.scene.elements[at(id)].extra["groupIds"] == group).map(|id| at(id)).max().unwrap();
        let new: Vec<usize> = (0..d.scene.elements.len()).filter(|&i| &d.scene.elements[i].extra["groupIds"] == group && !old.contains(&d.scene.elements[i].id)).collect();
        assert_eq!(new, (last_old + 1..last_old + 1 + new.len()).collect::<Vec<_>>());
        assert!(!new.is_empty());
    }
}

// spec: SHAPE-115
#[test]
fn shape_115_a_heading_that_another_element_names_stays_and_one_that_nothing_names_goes() {
    let ctx = ctx();
    let numbered = shape(&[("a", "left", "Line 1"), ("b", "left", "Line 2"), ("c", "right", "Screen")]);
    let named = shape(&[("a", "left", "Desk"), ("b", "left", "Camera"), ("c", "right", "Screen")]);
    for tied in [true, false] {
        let mut d = DrawingDoc::new(PathBuf::from("a.excalidraw"), "");
        d.insert_shape(&ctx, &numbered, &SetRef { origin: &Origin::Vault, version: "1" }, None, Pos2::ZERO).unwrap();
        let line = d.scene.elements.iter().position(|e| e.kind == "line" && matches!(read_label(e), Some(Label::Text(TextLabel::Run { .. })))).unwrap();
        let id = d.scene.elements[line].id.clone();
        if tied {
            let mut theirs = d.new_element("rectangle", Pos2::new(900.0, 900.0));
            theirs.extra.insert("boundElements".into(), json!([{"id": id, "type": "arrow"}]));
            d.scene.elements.push(theirs);
            d.changed();
        }
        update_to(&mut d, &ctx, named.clone());
        assert_eq!(d.scene.elements[line].is_deleted, !tied);
    }
}
