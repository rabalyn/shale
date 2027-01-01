//! Shapes in a drawing: the labels, inserting a shape and finding the devices again (SHAPE-015, SHAPE-016, SHAPE-050 to SHAPE-054,
//! SHAPE-065). The fixtures are what Excalidraw 0.18.1 and the Obsidian plugin 2.25.3 saved after moving, rewiring, copying and
//! ungrouping (`src/testdata/shapes/`).

use super::board::{read_board as find, read_label as read, write_label as write, Reading};
use super::shape_insert::SetRef;
use super::*;
use crate::diagram_canvas::{dark_variant, parse_color};
use crate::limits::MAX_DRAWING_ELEMENTS;
use crate::shapes::board::{BoardPort, BoardSlot, Cable, Device, End, PortId, ShapeRef, Why};
use crate::shapes::board_file::Refused;
use crate::shapes::label::{port_name, BoardLabel, DeviceLabel, Label, PortLabel, SlotLabel, TextLabel};
use crate::shapes::tint;
use crate::shapes::Way;
use crate::shapes::{shape_file, Cables, Dir, Origin, Shape as LibraryShape};

const EMPTY: &str = "";
const PLUGIN_EMPTY: &str = include_str!("../testdata/shapes/before.excalidraw.md");

fn library_shape() -> LibraryShape {
    let text = r#"format = 1
name = "Demo TX 1"
url = "https://example.com/tx-1"
source = "made up"
[[variants]]
article = "TX-1"
[[ports]]
id = "hdmi-in"
kind = "hdmi"
dir = "in"
side = "left"
label = "HDMI in"
[[ports]]
id = "out"
kind = "dtp"
modes = ["xtp"]
dir = "out"
side = "right"
label = "Output"
[[ports]]
id = "lan"
kind = "ethernet"
dir = "both"
side = "bottom"
label = "LAN"
protocol = "NAV"
cables = "several"
"#;
    shape_file(text, "demo/box/tx-1".into()).unwrap().shape
}

fn ctx() -> egui::Context {
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut out = ctx.run_ui(Default::default(), |_| {});
    out.textures_delta.clear();
    ctx
}

fn insert(d: &mut DrawingDoc, ctx: &egui::Context, at: Pos2) -> Result<(), Refused> {
    let origin = Origin::Addon("demo-addon".into());
    d.insert_shape(ctx, &library_shape(), &SetRef { origin: &origin, version: "3" }, Some("TX-1"), at)
}

fn doc(name: &str, text: &str) -> DrawingDoc {
    let d = DrawingDoc::new(PathBuf::from(name), text);
    assert_eq!(d.error, None);
    d
}

fn scene_of(text: &str, md: bool) -> Scene {
    Scene::from_file_text(Path::new(if md { "f.excalidraw.md" } else { "f.excalidraw" }), text).unwrap()
}

/// A port as `port id`, one of a board as `slot/port id`.
fn name_of(p: &PortId) -> String {
    p.slot.as_ref().map_or(p.port.clone(), |s| format!("{s}/{}", p.port))
}

/// The devices as `shape id: port ids` (a port that does not count has a `*`), in the order of the file.
fn summary(found: &Reading) -> Vec<String> {
    let port = |p: &BoardPort| format!("{}{}", name_of(&p.id), if p.counts { "" } else { "*" });
    found.page().devices.iter().map(|d| format!("{}: {}", d.shape.shape, d.ports.iter().map(port).collect::<Vec<_>>().join(" "))).collect()
}

/// The cables as `end -> end`: a port as `device number.port id`, another element as `other`, a free end as `free`.
fn cables(found: &Reading) -> Vec<String> {
    let end = |e: &End| match e {
        End::Port { device, port } => format!("{device}.{}", name_of(&found.page().devices[*device].ports[*port].id)),
        End::Other(_) => "other".into(),
        End::Free => "free".into(),
    };
    found.page().cables.iter().map(|Cable { from, to, .. }| format!("{} -> {}", end(from), end(to))).collect()
}

fn element<'a>(d: &'a DrawingDoc, device: &Device, port: &str) -> &'a Element {
    let id = device.ports.iter().find(|p| p.id.port == port).unwrap().handle.raw();
    d.scene.live().find(|e| e.id == id).unwrap()
}

// spec: SHAPE-015, SHAPE-050, SHAPE-065, SHAPE-029
#[test]
fn shape_015_an_inserted_shape_is_one_group_of_ordinary_elements_with_its_labels() {
    let ctx = ctx();
    let mut d = doc("a.excalidraw", EMPTY);
    insert(&mut d, &ctx, Pos2::new(500.0, 300.0)).unwrap();
    let live: Vec<&Element> = d.scene.live().collect();
    let kinds: Vec<&str> = live.iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(kinds, ["rectangle", "text", "text", "text", "text", "text", "ellipse", "ellipse", "ellipse", "line", "rectangle", "line", "ellipse", "rectangle"], "the body first, the picture last");
    let group = live[0].extra["groupIds"].clone();
    assert_eq!(group.as_array().unwrap().len(), 1);
    assert!(live.iter().all(|e| e.extra["groupIds"] == group && e.extra["boundElements"] == Value::Null));
    assert_eq!(d.ed.selection, live.iter().map(|e| e.id.clone()).collect::<Vec<_>>());
    let body = live[0];
    assert_eq!((body.background_color.as_str(), body.fill_style.as_str()), ("#ffffff", "solid"), "a click inside takes the device");
    assert_eq!(body.extra["link"], "https://example.com/tx-1");
    assert_eq!(read(body), Some(Label::Device(DeviceLabel { device: "demo/box/tx-1".into(), article: Some("TX-1".into()), set: "3".into(), origin: Some("demo-addon".into()), maker: None, maker_url: None, details: None, object: None })));
    let middle = body.bounds().center();
    assert!((middle.x - 500.0).abs() <= 1.0 && (middle.y - 300.0).abs() <= 1.0, "{middle:?}");
    let texts: Vec<&str> = live.iter().filter_map(|e| e.text.as_deref()).collect();
    assert_eq!(texts, ["Demo TX 1", "TX-1", "HDMI in", "Output (DTP/XTP)", "LAN"]);
    assert_eq!(read(live[1]), Some(Label::Text(TextLabel::Name)));
    assert_eq!(read(live[2]), Some(Label::Text(TextLabel::Article)));
    assert_eq!(read(live[4]), Some(Label::Text(TextLabel::Port { port: "out".into(), slot: None })));
    let lan = PortLabel { port: "lan".into(), label: Some("LAN".into()), kinds: vec!["ethernet".into()], dir: Dir::Both, cables: Cables::Several, protocol: Some("NAV".into()), slot: None, object: None };
    assert_eq!(read(live[8]), Some(Label::Port(lan)));
    assert!(live[6..9].iter().all(|e| is_bindable(e) && e.fill_style == "solid"), "an arrow binds to a port");
    // no label names an element
    let labels: String = live.iter().map(|e| e.extra["customData"].to_string()).collect();
    assert!(live.iter().all(|e| !labels.contains(&e.id)) && !labels.contains(group[0].as_str().unwrap()));
    assert!(d.dirty);
}

// spec: SHAPE-015
#[test]
fn shape_015_two_inserts_are_two_groups_and_two_devices_and_a_link_that_is_not_a_page_is_left_out() {
    let ctx = ctx();
    let mut d = doc("a.excalidraw", EMPTY);
    insert(&mut d, &ctx, Pos2::new(0.0, 0.0)).unwrap();
    insert(&mut d, &ctx, Pos2::new(900.0, 0.0)).unwrap();
    let found = find(&d.scene);
    assert_eq!(summary(&found), ["demo/box/tx-1: hdmi-in out lan", "demo/box/tx-1: hdmi-in out lan"]);
    assert_ne!(found.parts[0].group, found.parts[1].group);
    assert!(found.page().loose.is_empty());
    let mut shape = library_shape();
    shape.url = Some("file:///etc/passwd".into());
    let mut d = doc("a.excalidraw", EMPTY);
    d.insert_shape(&ctx, &shape, &SetRef { origin: &Origin::Vault, version: "1" }, None, Pos2::ZERO).unwrap();
    let body = &d.scene.elements[0];
    assert_eq!(body.extra["link"], Value::Null);
    assert!(matches!(read(body), Some(Label::Device(b)) if b.origin.as_deref() == Some("vault") && b.article.is_none()));
}

// spec: SHAPE-054
#[test]
fn shape_054_nothing_is_inserted_into_a_canvas_a_read_only_or_unreadable_drawing_or_a_full_one() {
    let ctx = ctx();
    let mut canvas = doc("a.canvas", r#"{"nodes":[],"edges":[]}"#);
    assert!(matches!(insert(&mut canvas, &ctx, Pos2::ZERO), Err(Refused::ReadOnly)));
    let mut shown = doc("a.canvas", r#"{"nodes":[],"edges":[]}"#);
    shown.read_only = None;
    assert!(matches!(insert(&mut shown, &ctx, Pos2::ZERO), Err(Refused::ReadOnly)), "a canvas, whatever else says");
    let mut locked = doc("a.excalidraw", SAMPLE_SCENE);
    locked.read_only = Some("why".into());
    assert_eq!(insert(&mut locked, &ctx, Pos2::ZERO), Err(Refused::ReadOnly));
    let mut broken = DrawingDoc::new(PathBuf::from("a.excalidraw"), "{ not json");
    assert_eq!(insert(&mut broken, &ctx, Pos2::ZERO), Err(Refused::Unreadable));
    let mut full = doc("a.excalidraw", SAMPLE_SCENE);
    let one = full.scene.elements[0].clone();
    full.scene.elements.resize(MAX_DRAWING_ELEMENTS - 13, one);
    assert_eq!(insert(&mut full, &ctx, Pos2::ZERO), Err(Refused::Full));
    for d in [&canvas, &shown, &locked, &broken] {
        assert!(!d.dirty && !d.history.can_undo() && d.ed.selection.is_empty());
    }
    assert_eq!((full.scene.elements.len(), full.dirty), (MAX_DRAWING_ELEMENTS - 13, false));
    full.scene.elements.pop();
    insert(&mut full, &ctx, Pos2::ZERO).unwrap();
    assert_eq!(full.scene.elements.len(), MAX_DRAWING_ELEMENTS, "up to the limit");
}

// spec: SHAPE-015, SHAPE-016
#[test]
fn shape_015_one_undo_gives_the_file_back_as_it_was_and_redo_brings_the_device() {
    let ctx = ctx();
    for (name, text) in [("a.excalidraw", SAMPLE_SCENE), ("a.excalidraw.md", PLUGIN_EMPTY)] {
        let mut d = doc(name, text);
        let before = d.file_text().unwrap();
        let devices = find(&d.scene).page().devices.len();
        insert(&mut d, &ctx, Pos2::new(2000.0, 0.0)).unwrap();
        let after = d.file_text().unwrap();
        d.undo();
        assert_eq!(d.file_text().unwrap(), before, "{name}");
        assert!(!d.history.can_undo(), "one step");
        d.redo();
        assert_eq!(d.file_text().unwrap(), after);
        assert_eq!(find(&d.scene).page().devices.len(), devices + 1);
    }
}

// spec: SHAPE-015, SHAPE-016, SHAPE-050
#[test]
fn shape_016_saved_and_read_again_it_is_the_same_device_in_both_file_types_without_the_library() {
    let ctx = ctx();
    for (name, md, text) in [("a.excalidraw", false, SAMPLE_SCENE), ("a.excalidraw.md", true, PLUGIN_EMPTY)] {
        let mut d = doc(name, text);
        insert(&mut d, &ctx, Pos2::new(2000.0, 0.0)).unwrap();
        let inserted = find(&d.scene);
        let saved = d.file_text().unwrap();
        // nothing of the library is at hand from here on
        let mut again = doc(name, &saved);
        let found = find(&again.scene);
        assert_eq!(summary(&found), summary(&inserted), "{name}");
        assert_eq!(found.page().devices.last().unwrap().shape, inserted.page().devices.last().unwrap().shape);
        assert_eq!(again.file_text().unwrap(), saved, "{name}: a second save changes nothing");
        assert_eq!(scene_of(&saved, md).live().filter(|e| e.extra.get("link").and_then(Value::as_str) == Some("https://example.com/tx-1")).count(), if md { 3 } else { 1 });
        // and it is edited like any other drawing
        again.ed.selection = vec![found.page().devices.last().unwrap().handle.raw().to_string()];
        again.ed.selection = again.whole_groups(&again.ed.selection.clone());
        assert_eq!(again.ed.selection.len(), 14);
        again.delete_selection();
        assert_eq!(find(&again.scene).page().devices.len(), inserted.page().devices.len() - 1);
    }
}

// spec: SHAPE-053
#[test]
fn shape_053_duplicate_group_and_ungroup_in_shale_keep_the_devices_apart() {
    let ctx = ctx();
    let mut d = doc("a.excalidraw", EMPTY);
    insert(&mut d, &ctx, Pos2::ZERO).unwrap();
    d.duplicate_selection();
    let found = find(&d.scene);
    assert_eq!(found.page().devices.len(), 2);
    assert_eq!(summary(&found)[0], summary(&found)[1]);
    // the two grouped together, and each with its own ports still
    d.ed.selection = d.scene.live().map(|e| e.id.clone()).collect();
    d.group_selection();
    let grouped = find(&d.scene);
    assert_eq!(summary(&grouped), summary(&found));
    assert!(grouped.page().loose.is_empty());
    d.ungroup_selection();
    assert_eq!(summary(&find(&d.scene)), summary(&found), "the outer group goes, the devices stay");
    // spec: DRAW-055
    d.ungroup_selection();
    assert_eq!(summary(&find(&d.scene)), summary(&found), "a device's own group is never taken");
    assert!(find(&d.scene).page().loose.is_empty());
}

fn group_of(e: &mut Element, groups: &[&str]) {
    e.extra.insert("groupIds".into(), json!(groups));
}

/// Two inserted devices; the elements of the first are `0..14`, those of the second `14..28`.
fn two(ctx: &egui::Context) -> DrawingDoc {
    let mut d = doc("a.excalidraw", EMPTY);
    insert(&mut d, ctx, Pos2::ZERO).unwrap();
    insert(&mut d, ctx, Pos2::new(900.0, 0.0)).unwrap();
    for (i, e) in d.scene.elements.iter_mut().enumerate() {
        group_of(e, &[if i < 14 { "a" } else { "b" }, "outer"]);
    }
    d
}

// spec: SHAPE-053
#[test]
fn shape_053_a_part_belongs_to_the_body_of_its_innermost_device_group_and_is_never_guessed() {
    let ctx = ctx();
    let both = ["demo/box/tx-1: hdmi-in out lan", "demo/box/tx-1: hdmi-in out lan"];
    // a port that was put into a further group with a decoration, and a body that was
    let mut d = two(&ctx);
    group_of(&mut d.scene.elements[6], &["deco", "a", "outer"]);
    group_of(&mut d.scene.elements[14], &["frame", "b", "outer"]);
    let found = find(&d.scene);
    assert_eq!((summary(&found), found.page().loose.len()), (both.map(String::from).to_vec(), 0));
    // the body of the first is gone: its parts are not given to the second one of the outer group
    let mut d = two(&ctx);
    d.scene.elements[0].is_deleted = true;
    let found = find(&d.scene);
    assert_eq!(summary(&found), [both[1]]);
    assert_eq!(found.page().loose.len(), 13);
    assert!(found.page().loose.iter().all(|l| l.why == Why::NoDevice));
    // two bodies in one device group: neither is taken
    let mut d = two(&ctx);
    for e in &mut d.scene.elements {
        group_of(e, &["one"]);
    }
    let found = find(&d.scene);
    assert!(found.page().devices.is_empty());
    assert_eq!(found.page().loose.len(), 28);
    assert!(found.page().loose.iter().all(|l| l.why == Why::TwoDevices));
    // a body without a group
    let mut d = two(&ctx);
    group_of(&mut d.scene.elements[0], &[]);
    let found = find(&d.scene);
    assert_eq!(summary(&found), [both[1]]);
    assert!(found.page().loose.iter().any(|l| l.handle.raw() == d.scene.elements[0].id && l.why == Why::Alone));
}

/// An arrow from the element `from` to the element `to`, bound in one of the three forms.
fn arrow(d: &mut DrawingDoc, from: Option<&str>, to: Option<&str>, form: usize) -> String {
    let mut a = d.new_element("arrow", Pos2::ZERO);
    let binding = |id: Option<&str>| {
        id.map_or(Value::Null, |id| match form {
            0 => json!({"elementId": id, "focus": 0, "gap": 4, "fixedPoint": [1, 0.5]}),
            1 => json!({"elementId": id, "mode": "orbit", "fixedPoint": [1, 0.5]}),
            _ => json!({"elementId": id, "focus": 0, "gap": null}),
        })
    };
    a.extra.insert("startBinding".into(), binding(from));
    a.extra.insert("endBinding".into(), binding(to));
    let id = a.id.clone();
    d.scene.elements.push(a);
    id
}

// spec: SHAPE-051
#[test]
fn shape_051_cables_come_from_the_bindings_of_arrows_in_every_form_and_from_nothing_else() {
    let ctx = ctx();
    let mut d = two(&ctx);
    let found = find(&d.scene);
    let (out, input) = (element(&d, &found.page().devices[0], "out").id.clone(), element(&d, &found.page().devices[1], "hdmi-in").id.clone());
    let body = found.page().devices[1].handle.raw().to_string();
    for form in 0..3 {
        arrow(&mut d, Some(&out), Some(&input), form);
    }
    arrow(&mut d, Some(&out), Some(&body), 0);
    arrow(&mut d, None, Some(&input), 1);
    arrow(&mut d, Some("gone"), Some(&input), 2);
    arrow(&mut d, Some(&body), None, 0);
    arrow(&mut d, None, None, 0);
    // a stale list on the port, an arrow lying on it, and a deleted arrow say nothing
    let lying = arrow(&mut d, None, None, 0);
    let port = d.scene.elements.iter_mut().find(|e| e.id == out).unwrap();
    port.extra.insert("boundElements".into(), json!([{"id": lying, "type": "arrow"}]));
    let deleted = arrow(&mut d, Some(&out), Some(&input), 0);
    d.scene.elements.iter_mut().find(|e| e.id == deleted).unwrap().is_deleted = true;
    let before = d.file_text().unwrap();
    assert_eq!(cables(&find(&d.scene)), ["0.out -> 1.hdmi-in", "0.out -> 1.hdmi-in", "0.out -> 1.hdmi-in", "0.out -> other", "free -> 1.hdmi-in", "free -> 1.hdmi-in"]);
    assert_eq!(d.file_text().unwrap(), before, "looking changes nothing");
}

// spec: SHAPE-053
#[test]
fn shape_053_a_copied_port_stays_visible_and_the_first_one_counts() {
    let ctx = ctx();
    let mut d = two(&ctx);
    let mut copy = d.scene.elements[6].clone();
    copy.id = "copy".into();
    d.scene.elements.insert(7, copy);
    let found = find(&d.scene);
    assert_eq!(summary(&found)[0], "demo/box/tx-1: hdmi-in hdmi-in* out lan");
    assert_eq!(found.page().devices[0].ports[1].handle.raw(), "copy");
    // a cable on the copy is still a cable of that port element
    arrow(&mut d, Some("copy"), None, 0);
    assert_eq!(find(&d.scene).page().cables[0].from, End::Port { device: 0, port: 1 });
}

// spec: SHAPE-051, SHAPE-053
#[test]
fn shape_051_the_files_of_both_programs_read_as_the_devices_and_cables_they_are() {
    let tx = "demo/tx-1: hdmi-in hdmi-out";
    let rx = "demo/rx-1: hdmi-in bus";
    // the third device was ungrouped, then rewired by hand
    let original = scene_of(include_str!("../testdata/shapes/excalidraw-0.18.1.excalidraw"), false);
    let found = find(&original);
    assert_eq!(summary(&found), [tx, rx, rx, rx]);
    assert_eq!(cables(&found), ["0.hdmi-out -> other", "free -> 1.bus", "other -> 1.bus", "other -> 1.hdmi-in"]);
    let ungrouped: Vec<&str> = found.page().loose.iter().filter(|l| l.why == Why::Alone).map(|l| l.handle.raw()).collect();
    assert_eq!(ungrouped, ["devCbodyxxxxxxxxxxxx"]);
    assert_eq!(found.page().loose.len(), 4, "the body and the three ports of the ungrouped device: {:?}", found.page().loose);
    for (text, md) in [(include_str!("../testdata/shapes/obsidian-plugin-2.25.3.excalidraw"), false), (include_str!("../testdata/shapes/obsidian-plugin-2.25.3.excalidraw.md"), true)] {
        let found = find(&scene_of(text, md));
        assert_eq!(summary(&found), [tx, rx, rx, rx], "md {md}");
        assert_eq!(cables(&found), ["0.hdmi-out -> other", "free -> 1.bus", "other -> 1.hdmi-in"], "md {md}");
    }
    let before = find(&scene_of(PLUGIN_EMPTY, true));
    let with_lan = "demo/tx-1: hdmi-in hdmi-out lan";
    assert_eq!(summary(&before), [with_lan, rx, with_lan]);
    assert_eq!(cables(&before), ["0.hdmi-out -> 1.hdmi-in", "0.lan -> 1.bus", "2.lan -> 1.bus"]);
}

/// `n` elements: devices of the inserted kind with a cable each.
fn many(ctx: &egui::Context, n: usize) -> Scene {
    let mut d = doc("a.excalidraw", EMPTY);
    insert(&mut d, ctx, Pos2::ZERO).unwrap();
    let mut port = d.scene.elements[8].id.clone();
    arrow(&mut d, Some(&port), None, 0);
    let one = d.scene.elements.clone();
    let mut scene = d.scene.clone();
    scene.elements.clear();
    for k in 0..n / one.len() {
        port = format!("{k}-{}", one[8].id);
        for (i, e) in one.iter().enumerate() {
            let mut e = e.clone();
            e.id = format!("{k}-{}", e.id);
            if i < 14 {
                group_of(&mut e, &[&format!("g{k}"), "all"]);
            } else {
                e.extra.insert("startBinding".into(), json!({"elementId": port}));
            }
            scene.elements.push(e);
        }
    }
    scene
}

// spec: SHAPE-051
#[test]
fn shape_051_the_work_grows_with_the_drawing_and_not_with_its_square() {
    let ctx = ctx();
    // a device of 14 elements and its cable
    let (small, large) = (find(&many(&ctx, 250 * 15)), find(&many(&ctx, 500 * 15)));
    assert_eq!((small.page().devices.len(), large.page().devices.len(), large.page().cables.len()), (250, 500, 500));
    assert_eq!(large.steps, 2 * small.steps);
    assert!(large.steps <= 5 * 500 * 15, "{}", large.steps);
    // a made-up list of groups does not make the work long
    let mut scene = many(&ctx, 15);
    let groups: Vec<String> = (0..10_000).map(|i| format!("x{i}")).collect();
    for e in &mut scene.elements {
        e.extra.insert("groupIds".into(), json!(groups));
    }
    assert!(find(&scene).steps <= 15 * 70);
}

fn with_custom(custom: Value) -> Element {
    let mut d = DrawingDoc::new(PathBuf::from("a.excalidraw"), EMPTY);
    let mut e = d.new_element("rectangle", Pos2::ZERO);
    e.extra.insert("customData".into(), custom);
    e
}

// spec: SHAPE-052
#[test]
fn shape_052_a_broken_or_hostile_label_is_no_label() {
    let body = json!({"device": "demo/tx-1", "set": "1"});
    let port = json!({"port": "a", "kinds": ["hdmi"], "dir": "in", "cables": "one"});
    let text = json!({"part": "port", "port": "a"});
    for good in [&body, &port, &text] {
        assert!(read(&with_custom(json!({"shale": good}))).is_some(), "{good}");
    }
    let long = "x".repeat(100_000);
    let mut broken = vec![json!(null), json!(7), json!("text"), json!([]), json!({}), json!({"shale": 3}), json!({"shale": []}), json!({"shale": {}})];
    let changes: Vec<(&Value, &str, Value)> = vec![
        (&body, "device", json!(7)),
        (&body, "device", json!("")),
        (&body, "device", json!(long)),
        (&body, "device", json!("a\u{202e}b")),
        (&body, "device", json!("a\nb")),
        (&body, "set", json!(null)),
        (&body, "article", json!(1)),
        (&body, "article", json!(long)),
        (&body, "origin", json!(["vault"])),
        (&body, "port", json!("a")),
        (&port, "port", json!("A b")),
        (&port, "port", json!(long)),
        (&port, "kinds", json!("hdmi")),
        (&port, "kinds", json!([])),
        (&port, "kinds", json!([1])),
        (&port, "kinds", json!(vec!["hdmi"; 100_000])),
        (&port, "kinds", json!(["a\u{0}"])),
        (&port, "dir", json!("up")),
        (&port, "cables", json!(2)),
        (&port, "protocol", json!(long)),
        (&text, "part", json!("other")),
        (&text, "part", json!(1)),
        (&text, "port", json!(1)),
    ];
    for (base, key, value) in changes {
        let mut label = base.clone();
        label[key] = value;
        broken.push(json!({"shale": label}));
    }
    for (base, key) in [(&body, "set"), (&port, "kinds"), (&port, "dir"), (&port, "cables"), (&text, "port")] {
        let mut label = base.clone();
        label.as_object_mut().unwrap().remove(key);
        broken.push(json!({"shale": label}));
    }
    for custom in broken {
        let e = with_custom(custom.clone());
        let kept = e.clone();
        assert_eq!(read(&e), None, "{}", custom.to_string().chars().take(200).collect::<String>());
        assert_eq!(e, kept);
    }
    // in a drawing it is an ordinary element and the file is as it was
    let ctx = ctx();
    let mut d = two(&ctx);
    d.scene.elements[6].extra.insert("customData".into(), json!({"shale": {"port": 5}}));
    let before = d.file_text().unwrap();
    let found = find(&d.scene);
    assert_eq!(summary(&found)[0], "demo/box/tx-1: out lan");
    assert_eq!(d.file_text().unwrap(), before);
}

// spec: SHAPE-050, SHAPE-065
#[test]
fn shape_050_writing_a_label_keeps_the_keys_it_does_not_know() {
    let mut e = with_custom(json!({"other-tool": [1], "legacyTextWrap": true, "shale": {"mine": 2, "article": "old", "port": "old"}}));
    let label = Label::Device(DeviceLabel { device: "a/b".into(), article: None, set: "1".into(), origin: None, maker: None, maker_url: None, details: None, object: None });
    assert!(write(&mut e, &label));
    assert_eq!(e.extra["customData"], json!({"other-tool": [1], "legacyTextWrap": true, "shale": {"mine": 2, "device": "a/b", "set": "1"}}));
    assert_eq!(read(&e), Some(label));
    for custom in [json!(5), json!({"shale": "theirs"})] {
        let mut e = with_custom(custom.clone());
        assert!(!write(&mut e, &Label::Text(TextLabel::Name)));
        assert_eq!(e.extra["customData"], custom);
    }
}

fn hdmi_board(slot: &str) -> SlotLabel {
    let board = BoardLabel { board: "demo/board/hdmi".into(), article: Some("B-1".into()), set: "3".into(), origin: Some("demo-addon".into()) };
    SlotLabel { slot: slot.into(), takes: "xtp-board".into(), board: Some(board) }
}

fn push(d: &mut DrawingDoc, kind: &str, group: &Value, label: Label) -> String {
    let mut e = d.new_element(kind, Pos2::ZERO);
    if kind == "text" {
        e.text = Some("In".into());
    }
    e.extra.insert("groupIds".into(), group.clone());
    assert!(write(&mut e, &label));
    let id = e.id.clone();
    d.scene.elements.push(e);
    id
}

/// An inserted device used as a frame, with two equal boards in the slots `in1` and `in2`: for each the cell, its name, a port and the
/// port's text, all in the group of the frame. No program part fits a board yet, so the test builds them.
fn frame(ctx: &egui::Context, name: &str, text: &str) -> DrawingDoc {
    let mut d = doc(name, text);
    insert(&mut d, ctx, Pos2::new(2000.0, 0.0)).unwrap();
    let group = d.scene.elements.last().unwrap().extra["groupIds"].clone();
    for slot in ["in1", "in2"] {
        push(&mut d, "rectangle", &group, Label::Slot(hdmi_board(slot)));
        push(&mut d, "text", &group, Label::Text(TextLabel::Slot(slot.into())));
        push(&mut d, "text", &group, Label::Text(TextLabel::Port { port: "hdmi".into(), slot: Some(slot.into()) }));
        let port = PortLabel { port: "hdmi".into(), label: None, kinds: vec!["hdmi".into()], dir: Dir::In, cables: Cables::One, protocol: None, slot: Some(slot.into()), object: None };
        push(&mut d, "ellipse", &group, Label::Port(port));
    }
    d
}

/// The cells as `slot=board` (a cell that does not count has a `*`).
fn slots(device: &Device) -> Vec<String> {
    let cell = |s: &BoardSlot| format!("{}={}{}", s.slot, s.board.as_ref().map_or("", |b| &b.shape), if s.counts { "" } else { "*" });
    device.slots.iter().map(cell).collect()
}

const FRAME: &str = "demo/box/tx-1: hdmi-in out lan in1/hdmi in2/hdmi";
const CELLS: [&str; 2] = ["in1=demo/board/hdmi", "in2=demo/board/hdmi"];

fn port_of(d: &DrawingDoc, device: &Device, name: &str) -> String {
    let id = device.ports.iter().find(|p| name_of(&p.id) == name).unwrap().handle.raw().to_string();
    assert!(d.scene.live().any(|e| e.id == id));
    id
}

// spec: SHAPE-068
#[test]
fn shape_068_two_equal_boards_in_one_frame_keep_their_ports_and_each_takes_a_cable() {
    let ctx = ctx();
    let mut d = frame(&ctx, "a.excalidraw", EMPTY);
    let found = find(&d.scene);
    assert_eq!(summary(&found), [FRAME]);
    assert_eq!(slots(&found.page().devices[0]), CELLS);
    assert_eq!(found.parts[0].texts.iter().filter(|(t, _)| matches!(t, TextLabel::Slot(_) | TextLabel::Port { slot: Some(_), .. })).count(), 4);
    for name in ["in1/hdmi", "in2/hdmi"] {
        let port = port_of(&d, &found.page().devices[0], name);
        arrow(&mut d, None, Some(&port), 0);
    }
    assert_eq!(cables(&find(&d.scene)), ["free -> 0.in1/hdmi", "free -> 0.in2/hdmi"]);
}

// spec: SHAPE-068, SHAPE-016
#[test]
fn shape_068_a_fitted_frame_is_the_same_after_saving_and_reading_both_file_types() {
    let ctx = ctx();
    for (name, text) in [("a.excalidraw", SAMPLE_SCENE), ("a.excalidraw.md", PLUGIN_EMPTY)] {
        let d = frame(&ctx, name, text);
        let saved = d.file_text().unwrap();
        let again = doc(name, &saved);
        let found = find(&again.scene);
        let device = found.page().devices.last().unwrap();
        assert_eq!(summary(&found).last().unwrap(), FRAME, "{name}");
        assert_eq!(slots(device), CELLS);
        let board = ShapeRef { shape: "demo/board/hdmi".into(), article: Some("B-1".into()), set: "3".into(), origin: Some(Origin::Addon("demo-addon".into())) };
        let cell = &device.slots[0];
        assert_eq!((cell.slot.as_str(), cell.takes.as_str(), cell.board.as_ref()), ("in1", "xtp-board", Some(&board)));
        assert_eq!(again.file_text().unwrap(), saved, "{name}: a second save changes nothing");
    }
}

// spec: SHAPE-068, SHAPE-065, SHAPE-052
#[test]
fn shape_068_a_cell_is_read_fitted_or_empty_and_a_broken_one_is_no_label() {
    for cell in [hdmi_board("in1"), SlotLabel { board: None, ..hdmi_board("in1") }] {
        let mut e = with_custom(json!({}));
        assert!(write(&mut e, &Label::Slot(cell.clone())));
        assert_eq!(read(&e), Some(Label::Slot(cell)));
    }
    let empty = json!({"part": "slot", "slot": "in1", "takes": "xtp-board"});
    let fitted = json!({"part": "slot", "slot": "in1", "takes": "xtp-board", "board": "demo/board/hdmi", "set": "1"});
    let name = json!({"part": "slot-name", "slot": "in1"});
    let port = json!({"port": "a", "kinds": ["hdmi"], "dir": "in", "cables": "one", "slot": "in1"});
    let port_text = json!({"part": "port", "port": "a", "slot": "in1"});
    for good in [&empty, &fitted, &name, &port, &port_text] {
        assert!(read(&with_custom(json!({"shale": good}))).is_some(), "{good}");
    }
    let long = "x".repeat(100_000);
    let changes: Vec<(&Value, &str, Value)> = vec![
        (&empty, "slot", json!(1)),
        (&empty, "slot", json!("In 1")),
        (&empty, "slot", json!(long)),
        (&empty, "takes", json!("")),
        (&empty, "takes", json!(long)),
        (&empty, "takes", json!("a\u{202e}b")),
        (&empty, "article", json!("B-1")),
        (&empty, "set", json!("1")),
        (&empty, "origin", json!("vault")),
        (&fitted, "board", json!(7)),
        (&fitted, "board", json!("")),
        (&fitted, "article", json!(long)),
        (&fitted, "origin", json!(3)),
        (&name, "slot", json!("A")),
        (&port, "slot", json!("A")),
        (&port_text, "slot", json!(1)),
    ];
    let mut broken = Vec::new();
    for (base, key, value) in changes {
        let mut label = base.clone();
        label[key] = value;
        broken.push(json!({"shale": label}));
    }
    for (base, key) in [(&empty, "slot"), (&empty, "takes"), (&fitted, "set"), (&name, "slot")] {
        let mut label = base.clone();
        label.as_object_mut().unwrap().remove(key);
        broken.push(json!({"shale": label}));
    }
    for custom in broken {
        let e = with_custom(custom.clone());
        assert_eq!(read(&e), None, "{}", custom.to_string().chars().take(200).collect::<String>());
    }
}

// spec: SHAPE-068, SHAPE-065
#[test]
fn shape_068_an_emptied_cell_keeps_nothing_of_the_board_that_was_in_it() {
    let mut e = with_custom(json!({"shale": {"mine": 2}}));
    assert!(write(&mut e, &Label::Slot(hdmi_board("in1"))));
    assert!(write(&mut e, &Label::Slot(SlotLabel { board: None, ..hdmi_board("in1") })));
    assert_eq!(e.extra["customData"], json!({"shale": {"mine": 2, "part": "slot", "slot": "in1", "takes": "xtp-board"}}));
}

// spec: SHAPE-068, SHAPE-053
#[test]
fn shape_068_a_duplicated_frame_has_its_boards_and_a_copy_in_one_slot_does_not_count() {
    let ctx = ctx();
    let mut d = frame(&ctx, "a.excalidraw", EMPTY);
    d.ed.selection = d.scene.live().map(|e| e.id.clone()).collect();
    d.duplicate_selection();
    let found = find(&d.scene);
    assert_eq!(summary(&found), [FRAME, FRAME]);
    assert_eq!(slots(&found.page().devices[1]), CELLS);

    let mut d = frame(&ctx, "a.excalidraw", EMPTY);
    let found = find(&d.scene);
    for id in [port_of(&d, &found.page().devices[0], "in1/hdmi"), found.page().devices[0].slots[0].handle.raw().to_string()] {
        let mut copy = d.scene.elements.iter().find(|e| e.id == id).unwrap().clone();
        copy.id = format!("copy-{id}");
        d.scene.elements.push(copy);
    }
    let found = find(&d.scene);
    assert_eq!(summary(&found), ["demo/box/tx-1: hdmi-in out lan in1/hdmi in2/hdmi in1/hdmi*"]);
    assert_eq!(slots(&found.page().devices[0]), ["in1=demo/board/hdmi", "in2=demo/board/hdmi", "in1=demo/board/hdmi*"]);
    // without its cell the ports of a slot stay ports of the frame, with their slot
    let cell = found.page().devices[0].slots[1].handle.raw().to_string();
    d.scene.elements.iter_mut().find(|e| e.id == cell).unwrap().is_deleted = true;
    assert!(summary(&find(&d.scene))[0].contains("in2/hdmi"));
}

// spec: SHAPE-050, SHAPE-051
#[test]
fn shape_050_data_on_an_arrow_that_shale_does_not_know_stays_and_the_arrow_stays_a_cable() {
    let ctx = ctx();
    let custom = json!({"other-tool": {"n": [1, 2.5, null]}, "shale": {"part": "cable", "type": "x", "length": 3}});
    for (name, text) in [("a.excalidraw", SAMPLE_SCENE), ("a.excalidraw.md", PLUGIN_EMPTY)] {
        let mut d = doc(name, text);
        insert(&mut d, &ctx, Pos2::new(2000.0, 0.0)).unwrap();
        insert(&mut d, &ctx, Pos2::new(2900.0, 0.0)).unwrap();
        let before = find(&d.scene);
        let n = before.page().devices.len();
        let (a, b) = (&before.page().devices[n - 2], &before.page().devices[n - 1]);
        let (from, to) = (element(&d, a, "out").id.clone(), element(&d, b, "hdmi-in").id.clone());
        let group = d.scene.live().find(|e| e.id == a.handle.raw()).unwrap().extra["groupIds"].clone();
        for grouped in [false, true] {
            let id = arrow(&mut d, Some(&from), Some(&to), 0);
            let e = d.scene.elements.iter_mut().find(|e| e.id == id).unwrap();
            e.extra.insert("customData".into(), custom.clone());
            if grouped {
                e.extra.insert("groupIds".into(), group.clone());
            }
        }
        let found = find(&d.scene);
        assert_eq!((summary(&found), &found.page().loose), (summary(&before), &before.page().loose), "{name}: no body, port or text, nothing loose");
        let cable = format!("{}.out -> {}.hdmi-in", n - 2, n - 1);
        assert_eq!(cables(&found)[before.page().cables.len()..], [cable.clone(), cable]);
        let saved = d.file_text().unwrap();
        let again = doc(name, &saved);
        let kept = again.scene.live().filter(|e| e.kind == "arrow" && e.extra.get("customData") == Some(&custom)).count();
        assert_eq!(kept, 2, "{name}: value for value");
        assert_eq!(cables(&find(&again.scene)), cables(&found));
        assert_eq!(again.file_text().unwrap(), saved);
    }
}

/// A device with a run at the left and one at the bottom.
fn switch() -> LibraryShape {
    let port = |id: &str, side: &str, label: &str| format!("[[ports]]\nid = \"{id}\"\nkind = \"hdmi\"\ndir = \"in\"\nside = \"{side}\"\nlabel = \"{label}\"\n");
    let ports = [port("a", "left", "HDMI in 1"), port("b", "left", "HDMI in 2"), port("c", "bottom", "Aux 3"), port("d", "bottom", "Aux 4")].concat();
    shape_file(&format!("format = 1\nname = \"Switch\"\n{ports}"), "demo/box/sw".into()).unwrap().shape
}

fn insert_switch(d: &mut DrawingDoc, ctx: &egui::Context) {
    d.insert_shape(ctx, &switch(), &SetRef { origin: &Origin::Vault, version: "1" }, None, Pos2::new(400.0, 300.0)).unwrap();
}

/// The headings and the line of the device, in the order of the file.
fn run_parts(d: &DrawingDoc) -> Vec<&Element> {
    d.scene.live().filter(|e| matches!(read(e), Some(Label::Text(TextLabel::Run { .. })))).collect()
}

// spec: SHAPE-102, SHAPE-065
#[test]
fn shape_102_heading_and_line_are_parts_of_the_device() {
    let ctx = ctx();
    let mut d = doc("a.excalidraw", EMPTY);
    insert_switch(&mut d, &ctx);
    let parts = run_parts(&d);
    assert_eq!(parts.iter().map(|e| (e.kind.as_str(), e.text.as_deref())).collect::<Vec<_>>(), [("text", Some("HDMI in")), ("text", Some("Aux (HDMI)")), ("line", None), ("line", None)]);
    let run = |port: &str| Some(Label::Text(TextLabel::Run { port: port.into(), slot: None }));
    assert_eq!(parts.iter().map(|e| read(e)).collect::<Vec<_>>(), [run("a"), run("c"), run("a"), run("c")]);
    for line in &parts[2..] {
        assert_eq!((line.stroke_width, line.stroke_style.as_str(), line.roughness, line.height), (1.0, "solid", 0.0, 0.0));
        assert!(line.points.len() == 2 && line.points[1] == [line.width, 0.0] && line.width > 0.0, "{:?}", line.points);
        assert_eq!((&line.extra["startBinding"], &line.extra["endBinding"], &line.extra["boundElements"]), (&Value::Null, &Value::Null, &Value::Null));
    }
    let ids: Vec<String> = parts.iter().map(|e| e.id.clone()).collect();
    let found = find(&d.scene);
    assert!(ids.iter().all(|id| found.parts[0].texts.iter().any(|t| &t.1 == id)), "parts of the device");
    assert!(found.page().loose.is_empty() && found.page().cables.is_empty());
    // duplicate, delete and undo take them along
    let elements = d.scene.live().count();
    assert_eq!(elements, 1 + 1 + 4 + 2 + 2 + 4 + 5, "with the five strokes of the plain box");
    d.duplicate_selection();
    assert_eq!(run_parts(&d).len(), 8);
    d.delete_selection();
    assert_eq!((run_parts(&d).len(), d.scene.live().count()), (4, elements));
    d.undo();
    assert_eq!(run_parts(&d).len(), 8);
    d.undo();
    d.undo();
    assert_eq!(d.scene.live().count(), 0, "one step");
    // the limit counts them
    let mut full = doc("a.excalidraw", SAMPLE_SCENE);
    let one = full.scene.elements[0].clone();
    full.scene.elements.resize(MAX_DRAWING_ELEMENTS - elements + 1, one);
    let origin = Origin::Vault;
    assert_eq!(full.insert_shape(&ctx, &switch(), &SetRef { origin: &origin, version: "1" }, None, Pos2::ZERO), Err(Refused::Full));
    full.scene.elements.pop();
    full.insert_shape(&ctx, &switch(), &SetRef { origin: &origin, version: "1" }, None, Pos2::ZERO).unwrap();
}

// spec: SHAPE-102, DRAW-037
#[test]
fn shape_102_an_arrow_end_on_a_heading_or_its_line_binds_to_neither() {
    let ctx = ctx();
    let mut d = doc("a.excalidraw", EMPTY);
    insert_switch(&mut d, &ctx);
    let parts: Vec<(String, Pos2)> = run_parts(&d).iter().map(|e| (e.id.clone(), e.bounds().center())).collect();
    assert_eq!(parts.len(), 4);
    for (_, at) in &parts {
        // the body under them, or a port near enough
        let found = d.find_snap(*at, None).map(|s| s.0);
        assert!(found.as_ref().is_some_and(|f| parts.iter().all(|p| p.0 != *f)), "{found:?}");
    }
}

/// The rule of a port's name on a label as it was read.
fn said_name<'a>(port: &'a PortLabel, at: &'a str) -> &'a str {
    port_name(port.label.as_deref(), &port.kinds, at)
}

// spec: SHAPE-103, SHAPE-065
#[test]
fn shape_103_a_port_keeps_its_full_name_whatever_stands_beside_it() {
    let ctx = ctx();
    for (name, text) in [("a.excalidraw", SAMPLE_SCENE), ("a.excalidraw.md", PLUGIN_EMPTY)] {
        let mut d = doc(name, text);
        insert_switch(&mut d, &ctx);
        let saved = d.file_text().unwrap();
        let again = doc(name, &saved);
        let found = find(&again.scene);
        let (device, own) = (found.page().devices.last().unwrap(), found.parts.last().unwrap());
        // the text of each port and the name it gives
        let named: Vec<(&str, &str)> = device
            .ports
            .iter()
            .map(|p| {
                let of_port = |t: &(TextLabel, String)| t.0 == TextLabel::Port { port: p.id.port.clone(), slot: None };
                let id = &own.texts.iter().find(|t| of_port(t)).unwrap().1;
                let at = again.scene.live().find(|e| &e.id == id).unwrap().text.as_deref().unwrap();
                (at, p.label.as_deref().unwrap())
            })
            .collect();
        assert_eq!(named, [("1", "HDMI in 1"), ("2", "HDMI in 2"), ("3", "Aux 3"), ("4", "Aux 4")], "{name}");
    }
    let port = |label: Option<&str>| PortLabel { port: "a".into(), label: label.map(String::from), kinds: vec!["hdmi".into()], dir: Dir::In, cables: Cables::One, protocol: None, slot: None, object: None };
    let full = port(Some("Input 3"));
    for shale in ["", "3", "Input 3", "Input 3 (HDMI)"] {
        assert_eq!(said_name(&full, shale), "Input 3", "{shale:?}");
    }
    for person in ["Camera", "4", "Input"] {
        assert_eq!(said_name(&full, person), person, "a person's text wins");
    }
    assert_eq!(said_name(&port(None), "3"), "3", "a file without the key");
    // a broken name makes no label, as every other broken optional value
    let good = json!({"port": "a", "kinds": ["hdmi"], "dir": "in", "cables": "one", "label": "HDMI in 1"});
    assert!(matches!(read(&with_custom(json!({"shale": good}))), Some(Label::Port(p)) if p.label.as_deref() == Some("HDMI in 1")));
    for bad in [json!(1), json!(""), json!("a\u{202e}b"), json!("a\nb"), json!("x".repeat(100_000))] {
        let mut label = good.clone();
        label["label"] = bad;
        assert_eq!(read(&with_custom(json!({"shale": label}))), None);
    }
}

// spec: SHAPE-053, SHAPE-097
#[test]
fn shape_097_a_body_that_is_no_device_still_lies_on_the_board() {
    let ctx = ctx();
    let lying = |d: &DrawingDoc| {
        let found = find(&d.scene);
        (found.page().devices.len(), found.page().shapes.iter().map(|s| s.shape.clone()).collect::<Vec<_>>())
    };
    let both = vec!["demo/box/tx-1".to_string(); 2];
    // two bodies in one device group
    let mut d = two(&ctx);
    for e in &mut d.scene.elements {
        group_of(e, &["one"]);
    }
    assert_eq!(lying(&d), (0, both.clone()));
    // a body without a group
    let mut d = two(&ctx);
    group_of(&mut d.scene.elements[0], &[]);
    assert_eq!(lying(&d), (1, both));
}

// spec: SHAPE-110, SHAPE-109, SHAPE-065
#[test]
fn shape_110_the_picture_and_the_mark_are_ordinary_labelled_parts_of_the_device_and_the_box_has_its_tint() {
    let ctx = ctx();
    let mut shape = library_shape();
    (shape.way, shape.picture) = (Way::Sink, crate::shapes::picture_named("display"));
    let mut d = doc("a.excalidraw", EMPTY);
    d.insert_shape(&ctx, &shape, &SetRef { origin: &Origin::Vault, version: "1" }, None, Pos2::ZERO).unwrap();
    let of = |part: TextLabel| d.scene.live().filter(|e| read(e) == Some(Label::Text(part.clone()))).cloned().collect::<Vec<Element>>();
    let (strokes, marks) = (of(TextLabel::Picture), of(TextLabel::Mark));
    assert_eq!(strokes.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(), ["rectangle", "rectangle", "line", "line"]);
    assert_eq!(marks.len(), 1);
    let body = d.scene.elements[0].clone();
    assert_eq!(body.background_color, "#d9ebff");
    assert!(strokes.iter().all(|e| e.stroke_color == body.stroke_color && e.background_color == "transparent" && body.bounds().contains_rect(e.bounds())));
    assert_eq!((marks[0].background_color.as_str(), marks[0].bounds().center()), (body.stroke_color.as_str(), body.bounds().min), "filled, on the corner");
    let width = strokes.iter().map(Element::bounds).fold(egui::Rect::NOTHING, egui::Rect::union).width();
    assert!(width > 60.0, "{width}");
    let found = find(&d.scene);
    assert!(found.parts[0].texts.len() >= 5 && found.page().loose.is_empty() && found.page().cables.is_empty());
    // saved, read again and saved: the same bytes; one undo takes all of it
    let saved = d.file_text().unwrap();
    assert_eq!(doc("a.excalidraw", &saved).file_text().unwrap(), saved);
    d.undo();
    assert_eq!(d.scene.live().count(), 0);
    d.redo();
    assert_eq!(d.file_text().unwrap(), saved);
}

// spec: SHAPE-110, DRAW-055
#[test]
fn shape_110_a_copied_device_has_its_picture_and_mark_in_its_own_group() {
    let ctx = ctx();
    let mut shape = library_shape();
    (shape.way, shape.picture) = (Way::Sink, crate::shapes::picture_named("display"));
    let mut d = doc("a.excalidraw", EMPTY);
    d.insert_shape(&ctx, &shape, &SetRef { origin: &Origin::Vault, version: "1" }, None, Pos2::ZERO).unwrap();
    d.duplicate_selection();
    let found = find(&d.scene);
    assert_eq!((found.page().devices.len(), found.page().loose.len()), (2, 0));
    let group = |id: &str| d.scene.live().find(|e| e.id == id).unwrap().extra["groupIds"].clone();
    let groups: Vec<Value> = found.page().devices.iter().map(|v| group(v.handle.raw())).collect();
    assert_ne!(groups[0], groups[1]);
    for (parts, of_body) in found.parts.iter().zip(&groups) {
        let count = |label: TextLabel| parts.texts.iter().filter(|(l, id)| *l == label && group(id) == *of_body).count();
        assert_eq!((count(TextLabel::Picture), count(TextLabel::Mark)), (4, 1));
    }
}

// spec: SHAPE-110
#[test]
fn shape_110_the_ink_reads_on_every_tint_in_the_light_and_the_dark_canvas() {
    let mut d = doc("a.excalidraw", EMPTY);
    let ink = parse_color(&d.new_element("text", Pos2::ZERO).stroke_color).unwrap();
    for way in [Way::Source, Way::Between, Way::Sink, Way::Support, Way::Both] {
        let fill = parse_color(tint(way)).unwrap();
        for (ink, fill) in [(ink, fill), (dark_variant(ink), dark_variant(fill))] {
            assert!(crate::themes::contrast(ink, fill) >= crate::themes::TEXT_CONTRAST, "{way:?}: {ink:?} on {fill:?}");
        }
    }
}
