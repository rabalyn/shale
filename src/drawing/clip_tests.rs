//! Copy, cut and paste (DRAW-043, DRAW-045): the clipboard of the tests, hostile texts, and whole ways from key to saved file. (A
//! child module of `drawing::ui_tests`, which has the harness.)

use super::*;
use crate::draw_editor::test_board;
use crate::draw_editor::Document;
use crate::drawing::clip::{read, LeftOut, Refusal};
use crate::drawing::copies::{room, STEPS};
use crate::editor::EditorAction;
use crate::limits::{MAX_DRAWING_ELEMENTS, MAX_DRAWING_FILE_BYTES, MAX_PASTE_BYTES, MAX_PASTE_ELEMENTS, MAX_PASTE_PICTURES, MAX_PASTE_POINTS, MAX_PASTE_STRING_BYTES};
use serde_json::{json, Value};

const SVG: &str = "data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=";

/// A picture of one pixel of this shade, as a `data:` address.
fn png(shade: u8) -> String {
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(1, 1, image::Rgba([shade, shade, shade, 255])).write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    format!("data:image/png;base64,{}", crate::encoding::base64_encode(&bytes))
}

fn shape(id: &str, x: f64) -> Value {
    json!({"id": id, "type": "rectangle", "x": x, "y": 0, "width": 100, "height": 60, "groupIds": [], "boundElements": null})
}

fn label(id: &str, of: &str) -> Value {
    json!({"id": id, "type": "text", "x": 30, "y": 20, "width": 40, "height": 20, "text": "Ab", "fontSize": 16, "containerId": of})
}

fn arrow(id: &str, from: &str, to: &str) -> Value {
    json!({"id": id, "type": "arrow", "x": 100, "y": 30, "width": 100, "height": 0, "points": [[0, 0], [100, 0]],
        "startBinding": {"elementId": from, "focus": 0, "gap": 1}, "endBinding": {"elementId": to, "focus": 0, "gap": 1}})
}

fn clipboard(elements: Vec<Value>, files: Value) -> String {
    json!({"type": "excalidraw/clipboard", "elements": elements, "files": files}).to_string()
}

fn doc(elements: Vec<Value>, files: Value) -> (H, DrawingDoc) {
    let text = json!({"type": "excalidraw", "version": 2, "elements": elements, "appState": {}, "files": files}).to_string();
    let mut d = DrawingDoc::new(PathBuf::from("clip.excalidraw"), &text);
    let mut h = H::new();
    h.settle(&mut d);
    over_the_canvas(&mut h, &mut d);
    (h, d)
}

/// The canvas takes the keys while the pointer is over it.
fn over_the_canvas(h: &mut H, d: &mut DrawingDoc) {
    h.frame(d, vec![Event::PointerMoved(Pos2::new(700.0, 900.0))]);
}

/// Two boxes, the first labelled, with an arrow between them, the three in a group.
fn pair() -> (H, DrawingDoc) {
    let grouped = |mut v: Value| {
        v["groupIds"] = json!(["in", "out"]);
        v
    };
    let mut a = grouped(shape("a", 0.0));
    a["boundElements"] = json!([{"id": "t", "type": "text"}, {"id": "l", "type": "arrow"}]);
    let mut b = grouped(shape("b", 200.0));
    b["boundElements"] = json!([{"id": "l", "type": "arrow"}]);
    doc(vec![a, grouped(label("t", "a")), b, grouped(arrow("l", "a", "b"))], json!({}))
}

fn event(h: &mut H, d: &mut DrawingDoc, e: Event) {
    h.frame(d, vec![e]);
    h.settle(d);
}

/// What the drawing told the person since the last call.
fn said(h: &mut H) -> Vec<String> {
    h.actions
        .drain(..)
        .filter_map(|a| match a {
            DrawingAction::Editor(EditorAction::Say(s)) => Some(s),
            _ => None,
        })
        .collect()
}

fn live(d: &DrawingDoc) -> Vec<&Element> {
    d.scene.live().collect()
}

fn clip_text() -> String {
    test_board(|b| b.text.clone().unwrap_or_default())
}

// spec: DRAW-045
#[test]
fn draw_045_a_text_that_is_no_drawing_or_cannot_be_read_is_refused() {
    for (text, why) in [
        ("plain words", Refusal::Other),
        ("{\"a\": 1}", Refusal::Other),
        ("{not json", Refusal::Other),
        ("{\"type\":\"excalidraw/clipboard\",\"elements\":[", Refusal::Unreadable),
        ("{\"type\":\"excalidraw/clipboard\",\"elements\":7}", Refusal::Unreadable),
        ("{\"type\":\"excalidraw\",\"elements\":[{\"x\":1e999}]}", Refusal::Unreadable),
        ("{\"type\":\"excalidraw-api/clipboard\",\"elements\":[]}", Refusal::Shorthand),
    ] {
        assert_eq!(read(text, &[]).err(), Some(why), "{text}");
    }
    let deep = format!("{{\"type\":\"excalidraw\",\"elements\":{}{}}}", "[".repeat(100_000), "]".repeat(100_000));
    assert_eq!(read(&deep, &[]).err(), Some(Refusal::Unreadable));
}

// spec: DRAW-045
#[test]
fn draw_045_the_limits_take_their_value_and_refuse_one_more() {
    let count = |text: String| read(&text, &[]).map(|p| p.elements.len() + p.files.len());
    let many = |n: usize| clipboard((0..n).map(|i| shape(&i.to_string(), 0.0)).collect(), json!({}));
    assert_eq!(count(many(MAX_PASTE_ELEMENTS)), Ok(MAX_PASTE_ELEMENTS));
    assert_eq!(count(many(MAX_PASTE_ELEMENTS + 1)), Err(Refusal::TooLarge));
    let points = |n: usize| clipboard(vec![json!({"id": "l", "type": "freedraw", "x": 0, "y": 0, "points": vec![[1, 1]; n]})], json!({}));
    assert_eq!(count(points(MAX_PASTE_POINTS)), Ok(1));
    assert_eq!(count(points(MAX_PASTE_POINTS + 1)), Err(Refusal::TooLarge));
    let words = |n: usize| {
        let mut t = label("t", "");
        t["text"] = json!("x".repeat(n));
        clipboard(vec![t], json!({}))
    };
    assert_eq!(count(words(MAX_PASTE_STRING_BYTES)), Ok(1));
    assert_eq!(count(words(MAX_PASTE_STRING_BYTES + 1)), Err(Refusal::TooLarge));
    let files = |n: usize| clipboard(vec![], Value::Object((0..n).map(|i| (i.to_string(), json!({}))).collect()));
    assert_eq!(count(files(MAX_PASTE_PICTURES)), Ok(0));
    assert_eq!(count(files(MAX_PASTE_PICTURES + 1)), Err(Refusal::TooLarge));
    let long = |n: usize| {
        let text = clipboard(vec![shape("a", 0.0)], json!({}));
        format!("{text}{}", " ".repeat(n - text.len()))
    };
    assert_eq!(count(long(MAX_PASTE_BYTES)), Ok(1));
    assert_eq!(count(long(MAX_PASTE_BYTES + 1)), Err(Refusal::TooLarge));
}

// spec: DRAW-045
#[test]
fn draw_045_what_cannot_be_an_element_is_left_out_and_counted() {
    let with = |key: &str, v: Value| {
        let mut e = shape("a", 0.0);
        e[key] = v;
        e
    };
    let text = clipboard(
        vec![
            shape("ok", 0.0),
            with("type", json!("hologram")),
            with("type", json!("iframe")),
            json!(7),
            with("x", json!("left")),
            with("x", json!(1.1e7)),
            with("width", json!(null)),
            json!({"id": "n", "type": "rectangle", "x": 0, "y": 0, "width": 0, "height": 0}),
            json!({"id": "l", "type": "line", "x": 0, "y": 0, "points": [[0, 0]]}),
            json!({"id": "f", "type": "line", "x": 9e6, "y": 0, "points": [[0, 0], [2e6, 0]]}),
            json!({"id": "i", "type": "image", "x": 0, "y": 0, "width": 9, "height": 9}),
            with("isDeleted", json!(true)),
        ],
        json!({}),
    );
    let pasted = read(&text, &[]).unwrap();
    assert_eq!(pasted.elements.len(), 1);
    assert_eq!(pasted.left_out, LeftOut { unknown: 2, iframes: 1, unusable: 7, ..Default::default() });
    let said = pasted.left_out.message().unwrap();
    assert!(said.contains('2') && said.contains('7'), "{said}");
}

// spec: DRAW-045
#[test]
fn draw_045_a_field_of_the_wrong_kind_has_the_value_of_a_new_element() {
    let mut e = shape("a", 0.0);
    let wrong = [
        ("strokeColor", json!(7)),
        ("fillStyle", json!("lava")),
        ("strokeWidth", json!(-1)),
        ("opacity", json!(101)),
        ("angle", json!(2e7)),
        ("seed", json!("x")),
        ("locked", json!("yes")),
        ("groupIds", json!([1])),
        ("startBinding", json!({"elementId": 4})),
        ("roundness", json!("round")),
    ];
    for (k, v) in &wrong {
        e[*k] = v.clone();
    }
    e["index"] = json!("a1");
    e["newer"] = json!({"__proto__": {"x": 1}, "constructor": 2, "prototype": 3, "kept": true});
    e["customData"] = json!({"shale": {"details": "d", "object": "o", "kept": 1}});
    let pasted = read(&clipboard(vec![e], json!({})), &[]).unwrap();
    let got = serde_json::to_value(&pasted.elements[0]).unwrap();
    assert_eq!((got["strokeColor"].clone(), got["fillStyle"].clone(), got["strokeWidth"].clone(), got["opacity"].clone()), (json!("#1e1e1e"), json!("hachure"), json!(1.0), json!(100.0)));
    assert_eq!((got["angle"].clone(), got["seed"].clone()), (json!(0.0), json!(0)));
    for k in ["locked", "groupIds", "startBinding", "roundness"] {
        assert!(got.get(k).is_none(), "{k}");
    }
    assert_eq!(got["newer"], json!({"kept": true}));
    assert_eq!(got["customData"], json!({"shale": {"kept": 1}}));
}

// spec: DRAW-045
#[test]
fn draw_045_links_and_pictures_that_may_not_come_are_dropped() {
    let linked = |id: &str, link: &str| {
        let mut e = shape(id, 0.0);
        e["link"] = json!(link);
        e
    };
    let links = ["https://example.org", "HTTP://example.org", "mailto:a@example.org", "[[A note]]", "javascript:alert(1)", "file:///etc/x", "data:text/html,x", " javascript:x"];
    let pasted = read(&clipboard(links.iter().map(|l| linked(l, l)).collect(), json!({})), &[]).unwrap();
    assert_eq!(pasted.elements.iter().filter(|e| e.extra.contains_key("link")).count(), 4);
    assert_eq!(pasted.left_out.links, 4);
    let image = |id: &str| json!({"id": id, "type": "image", "x": 0, "y": 0, "width": 9, "height": 9, "fileId": id});
    let files = json!({"p": {"dataURL": png(0)}, "s": {"dataURL": SVG}, "b": {"dataURL": "data:image/png;base64,AAAA"}, "h": {"dataURL": "https://example.org/a.png"}});
    let text = clipboard(["p", "s", "b", "h", "none"].map(image).to_vec(), files);
    let pasted = read(&text, &[]).unwrap();
    assert_eq!(pasted.files.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), ["p"]);
    assert_eq!((pasted.left_out.svg, pasted.left_out.pictures), (1, 3));
    let own = read(&text, &[("s".to_string(), SVG.to_string())]).unwrap();
    assert_eq!((own.files.len(), own.left_out.svg), (2, 0), "what this Shale copied itself");
}

// spec: DRAW-043
#[test]
fn draw_043_copy_and_paste_make_copies_of_their_own_that_keep_their_references() {
    let (mut h, mut d) = pair();
    d.ed.selection = vec!["a".into(), "b".into(), "l".into()];
    event(&mut h, &mut d, Event::Copy);
    assert!(said(&mut h).is_empty());
    let text = clip_text();
    let mut ids = Vec::new();
    for round in 1..=2 {
        event(&mut h, &mut d, Event::Paste(text.clone()));
        assert_eq!(live(&d).len(), 4 + 4 * round);
        let new = &d.scene.elements[d.scene.elements.len() - 4..];
        let [a, t, b, l] = new else { panic!() };
        assert_eq!(d.ed.selection, [a.id.clone(), b.id.clone(), l.id.clone()]);
        assert_eq!(t.extra["containerId"], json!(a.id));
        assert_eq!((l.extra["startBinding"]["elementId"].clone(), l.extra["endBinding"]["elementId"].clone()), (json!(a.id), json!(b.id)));
        assert_eq!(a.extra["boundElements"], json!([{"id": t.id, "type": "text"}, {"id": l.id, "type": "arrow"}]));
        let groups = a.extra["groupIds"].clone();
        assert!(new.iter().all(|e| e.extra["groupIds"] == groups), "one copy, one set of groups");
        assert!(groups.as_array().unwrap().len() == 2 && groups[0] != "in" && groups[1] != "out" && groups[0] != groups[1]);
        ids.extend(new.iter().map(|e| e.id.clone()));
        ids.push(groups[0].as_str().unwrap().to_string());
    }
    let n = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), n, "pasted twice, nothing is shared");
    // saved and read again
    let back = DrawingDoc::new(PathBuf::from("again.excalidraw"), &d.file_text().unwrap());
    assert_eq!(back.scene.elements.len(), d.scene.elements.len());
    for (read, held) in back.scene.elements.iter().zip(&d.scene.elements) {
        assert_eq!((&read.id, &read.kind, &read.text, &read.extra), (&held.id, &held.kind, &held.text, &held.extra));
        assert!((read.x - held.x).abs() < 1e-6 && (read.y - held.y).abs() < 1e-6);
    }
}

// spec: DRAW-043
#[test]
fn draw_043_an_arrow_whose_other_end_stays_behind_ends_free_and_goes_into_another_drawing() {
    let (mut h, mut d) = pair();
    d.ed.selection = vec!["a".into(), "l".into()];
    event(&mut h, &mut d, Event::Copy);
    let (mut h2, mut other) = doc(vec![], json!({}));
    event(&mut h2, &mut other, Event::Paste(clip_text()));
    let [a, _, l] = &other.scene.elements[..] else { panic!("{:?}", other.scene.elements) };
    assert_eq!(l.extra["startBinding"]["elementId"], json!(a.id));
    assert_eq!(l.extra["endBinding"], Value::Null);
}

// spec: DRAW-043
#[test]
fn draw_043_the_keys_and_the_menu_paste_what_the_clipboard_holds_and_the_bytes_come_back_with_undo() {
    let (mut h, mut d) = doc(vec![shape("a", 0.0)], json!({}));
    let before = d.file_text().unwrap();
    test_board(|b| b.text = Some(clipboard(vec![shape("z", 500.0), json!({"id": "i", "type": "image", "x": 0, "y": 0, "width": 9, "height": 9, "fileId": "p"})], json!({"p": {"dataURL": png(0)}}))));
    h.key(&mut d, Key::V, Modifiers::COMMAND);
    h.settle(&mut d);
    assert_eq!(live(&d).len(), 3);
    assert!(d.file_text().unwrap().contains("iVBORw0KGgo"));
    d.undo();
    h.settle(&mut d);
    assert_eq!(d.file_text().unwrap(), before, "no element and no picture is left of it");
    d.redo();
    assert!(d.file_text().unwrap().contains("iVBORw0KGgo"), "and back with redo");
}

// spec: DRAW-045
#[test]
fn draw_045_a_picture_never_swaps_one_that_is_there() {
    let image = json!({"id": "i", "type": "image", "x": 0, "y": 0, "width": 9, "height": 9, "fileId": "p"});
    let (held, other) = (png(0), png(200));
    let (mut h, mut d) = doc(vec![image.clone()], json!({"p": {"id": "p", "dataURL": held}}));
    event(&mut h, &mut d, Event::Paste(clipboard(vec![image.clone()], json!({"p": {"dataURL": held}}))));
    assert_eq!(d.scene.files.len(), 1, "the same content is used again");
    event(&mut h, &mut d, Event::Paste(clipboard(vec![image], json!({"p": {"dataURL": other}}))));
    assert_eq!(d.scene.files.len(), 2);
    assert_eq!(d.scene.files["p"]["dataURL"], json!(held));
    let new = live(&d).last().unwrap().extra["fileId"].as_str().unwrap().to_string();
    assert_eq!((new != "p", d.scene.files[&new]["dataURL"].clone()), (true, json!(other)));
}

// spec: DRAW-043
#[test]
fn draw_043_a_cut_deletes_only_what_the_clipboard_gave_back() {
    let (mut h, mut d) = pair();
    let before = d.file_text().unwrap();
    d.ed.selection = vec!["a".into(), "b".into(), "l".into()];
    for (refuses, gives) in [(true, None), (false, Some("something else".to_string()))] {
        test_board(|b| (b.refuses, b.gives) = (refuses, gives));
        event(&mut h, &mut d, Event::Cut);
        assert_eq!(said(&mut h), [crate::i18n::tr("draw-cut-failed")]);
        assert_eq!(d.file_text().unwrap(), before);
    }
    test_board(|b| (b.refuses, b.gives) = (false, None));
    h.key(&mut d, Key::X, Modifiers::COMMAND);
    h.settle(&mut d);
    assert!(live(&d).is_empty() && said(&mut h).is_empty());
    assert_eq!(read(&clip_text(), &[]).unwrap().elements.len(), 4);
    d.undo();
    assert_eq!(live(&d).len(), 4, "one step");
}

// spec: DRAW-043
#[test]
fn draw_043_a_cut_that_would_lose_something_deletes_nothing() {
    let image = json!({"id": "i", "type": "image", "x": 0, "y": 0, "width": 9, "height": 9, "fileId": "gone"});
    let odd = json!({"id": "o", "type": "hologram", "x": 0, "y": 0, "width": 9, "height": 9});
    for e in [image, odd] {
        let (mut h, mut d) = doc(vec![e, shape("a", 0.0)], json!({}));
        let before = d.file_text().unwrap();
        d.ed.selection = d.scene.elements.iter().map(|e| e.id.clone()).collect();
        event(&mut h, &mut d, Event::Cut);
        assert!(said(&mut h)[0].starts_with(&crate::i18n::tr("draw-cut-not")));
        assert_eq!(d.file_text().unwrap(), before);
    }
}

// spec: DRAW-043
#[test]
fn draw_043_an_svg_comes_along_only_with_the_text_this_shale_copied() {
    let image = json!({"id": "i", "type": "image", "x": 0, "y": 0, "width": 9, "height": 9, "fileId": "s"});
    let (mut h, mut d) = doc(vec![image], json!({"s": {"id": "s", "dataURL": SVG}}));
    d.ed.selection = vec!["i".into()];
    event(&mut h, &mut d, Event::Copy);
    assert_eq!(said(&mut h), [crate::i18n::tr_count("draw-copy-kept-here", 1)]);
    let text = clip_text();
    assert!(!text.contains("svg"));
    let (mut h2, mut other) = doc(vec![], json!({}));
    event(&mut h2, &mut other, Event::Paste(text.clone()));
    assert_eq!(other.scene.files["s"]["dataURL"], SVG);
    let (mut h3, mut third) = doc(vec![], json!({}));
    event(&mut h3, &mut third, Event::Paste(format!("{text} ")));
    assert!(third.scene.elements.is_empty(), "another text: the picture is not there");
}

// spec: DRAW-043
#[test]
fn draw_043_nothing_of_the_vault_and_no_details_of_a_device_go_to_the_clipboard() {
    let mut a = shape("a", 0.0);
    a["customData"] = json!({"shale": {"details": "secret.md", "object": "o1"}});
    a["frameId"] = json!("elsewhere");
    let (mut h, mut d) = doc(vec![a], json!({}));
    d.ed.selection = vec!["a".into()];
    event(&mut h, &mut d, Event::Copy);
    let text = clip_text();
    for gone in ["secret.md", "o1", "elsewhere", "clip.excalidraw"] {
        assert!(!text.contains(gone), "{gone}: {text}");
    }
}

// spec: DRAW-043
#[test]
fn draw_043_a_paste_steps_aside_from_the_same_thing_and_lands_where_the_menu_was_opened() {
    let (mut h, mut d) = doc(vec![], json!({}));
    let text = clipboard(vec![shape("z", 0.0)], json!({}));
    let at = H::screen(&d, Pos2::new(400.0, 300.0));
    h.frame(&mut d, vec![Event::PointerMoved(at)]);
    event(&mut h, &mut d, Event::Paste(text.clone()));
    event(&mut h, &mut d, Event::Paste(text));
    let [a, b] = &d.scene.elements[..] else { panic!() };
    assert!((a.x - 350.0).abs() < 1.0 && (a.y - 270.0).abs() < 1.0, "{} {}", a.x, a.y);
    assert!((b.x - a.x - 10.0).abs() < 0.01 && (b.y - a.y - 10.0).abs() < 0.01, "{} {}", b.x, b.y);
}

// spec: DRAW-043
#[test]
fn draw_043_a_plugin_drawing_takes_shapes_and_refuses_pictures() {
    let file = crate::drawing::excalidraw_md::new_file(&Default::default());
    let mut d = DrawingDoc::new(PathBuf::from("p.excalidraw.md"), &file);
    let mut h = H::new();
    h.settle(&mut d);
    over_the_canvas(&mut h, &mut d);
    let image = json!({"id": "i", "type": "image", "x": 0, "y": 0, "width": 9, "height": 9, "fileId": "p"});
    event(&mut h, &mut d, Event::Paste(clipboard(vec![image, shape("a", 0.0)], json!({"p": {"dataURL": png(0)}}))));
    assert_eq!(said(&mut h), [crate::i18n::tr("draw-paste-no-pictures-here")]);
    assert!(d.scene.elements.is_empty() && !d.dirty);
    event(&mut h, &mut d, Event::Paste(clipboard(vec![shape("a", 0.0)], json!({}))));
    assert_eq!(live(&d).len(), 1);
}

// spec: DRAW-043
#[test]
fn draw_043_duplicate_keeps_the_arrows_between_the_copied_shapes() {
    let (mut h, mut d) = pair();
    d.ed.selection = vec!["a".into(), "b".into(), "l".into()];
    h.key(&mut d, Key::D, Modifiers::COMMAND);
    let [a, _, b, l] = &d.scene.elements[4..] else { panic!("{:?}", d.scene.elements) };
    assert_eq!((l.extra["startBinding"]["elementId"].clone(), l.extra["endBinding"]["elementId"].clone()), (json!(a.id), json!(b.id)));
}

// spec: DRAW-045
#[test]
fn draw_045_room_takes_the_limits_of_an_opened_drawing_and_refuses_one_more() {
    assert!(room(MAX_DRAWING_ELEMENTS, || Ok(MAX_DRAWING_FILE_BYTES)).is_ok());
    assert!(room(MAX_DRAWING_ELEMENTS + 1, || Ok(0)).is_err());
    assert!(room(0, || Ok(MAX_DRAWING_FILE_BYTES + 1)).is_err());
}

// spec: DRAW-045
#[test]
fn draw_045_a_paste_or_duplicate_over_the_element_limit_changes_nothing_and_the_rest_can_be_edited() {
    let (_, mut d) = doc(vec![shape("a", 0.0)], json!({}));
    let mut gone = d.scene.elements[0].clone();
    (gone.id, gone.is_deleted) = ("gone".into(), true);
    d.scene.elements.resize(MAX_DRAWING_ELEMENTS, gone);
    let refused = crate::i18n::tr("draw-too-large-to-add");
    assert_eq!(d.paste_text(&clipboard(vec![shape("z", 500.0)], json!({})), &[], Pos2::ZERO), Err(refused.clone()));
    d.ed.selection = vec!["a".into()];
    d.duplicate_selection();
    assert_eq!(d.ed.said.take(), Some(refused));
    assert_eq!((d.scene.elements.len(), d.dirty, d.history.can_undo()), (MAX_DRAWING_ELEMENTS, false, false));
    Document::delete_selection(&mut d);
    assert!(d.scene.elements[0].is_deleted);
}

/// A plugin drawing with its data as plain JSON, so the size of the file follows the size of what is in it.
fn plain_plugin_file(pad: usize) -> String {
    format!(
        "---\n\nexcalidraw-plugin: parsed\n\n---\n# Excalidraw Data\n\n## Text Elements\n%%\n## Drawing\n```json\n{{\"type\":\"excalidraw\",\"version\":2,\"elements\":[],\"appState\":{{\"pad\":\"{}\"}},\"files\":{{}}}}\n```\n%%",
        "x".repeat(pad)
    )
}

// spec: DRAW-045
#[test]
fn draw_045_a_paste_up_to_the_file_limit_opens_again_and_one_byte_more_is_refused() {
    let text = clipboard(vec![shape("z", 0.0)], json!({}));
    let paste = |pad: usize| {
        let mut d = DrawingDoc::new(PathBuf::from("p.excalidraw.md"), &plain_plugin_file(pad));
        assert_eq!(d.error, None);
        d.rng = Rng::new(7);
        let said = d.paste_text(&text, &[], Pos2::ZERO);
        (d, said)
    };
    let (small, _) = paste(0);
    let pad = MAX_DRAWING_FILE_BYTES - small.file_text().unwrap().len();
    let (d, said) = paste(pad);
    assert_eq!(said, Ok(None));
    let saved = d.file_text().unwrap();
    assert_eq!(saved.len(), MAX_DRAWING_FILE_BYTES);
    let back = DrawingDoc::new(PathBuf::from("p.excalidraw.md"), &saved);
    assert_eq!((back.error, back.scene.elements.len()), (None, 1));
    let (d, said) = paste(pad + 1);
    assert_eq!(said, Err(crate::i18n::tr("draw-too-large-to-add")));
    assert!(d.scene.elements.is_empty() && !d.dirty);
}

// spec: DRAW-043
#[test]
fn draw_043_a_cut_leaves_a_selected_label_whose_shape_is_not_selected() {
    let (mut h, mut d) = pair();
    for e in &mut d.scene.elements {
        e.extra.insert("groupIds".into(), json!([]));
    }
    d.ed.selection = vec!["t".into(), "b".into()];
    event(&mut h, &mut d, Event::Cut);
    let left: Vec<&str> = live(&d).iter().map(|e| e.id.as_str()).collect();
    assert_eq!(left, ["a", "t", "l"]);
    assert_eq!(read(&clip_text(), &[]).unwrap().elements.len(), 1);
}

// spec: DRAW-043
#[test]
fn draw_043_the_work_of_a_copy_grows_with_its_size_and_no_faster() {
    let steps = |n: usize| {
        let mut elements = vec![shape("a", 0.0)];
        elements.extend((0..n).map(|i| arrow(&format!("l{i}"), "a", "a")));
        let (_, mut d) = doc(elements, json!({}));
        d.ed.selection = d.scene.elements.iter().map(|e| e.id.clone()).collect();
        STEPS.set(0);
        d.duplicate_selection();
        let copy = &d.scene.elements[n + 1];
        assert_eq!(copy.extra["boundElements"].as_array().map(Vec::len), Some(n), "each arrow once");
        STEPS.get()
    };
    let (small, large) = (steps(100), steps(200));
    assert!(large < small * 3, "{small} {large}");
}

// spec: DRAW-043
#[test]
fn draw_043_a_paste_into_a_file_that_takes_nothing_says_why() {
    let (mut h, mut d) = (H::new(), DrawingDoc::new(PathBuf::from("c.canvas"), "{}"));
    h.settle(&mut d);
    over_the_canvas(&mut h, &mut d);
    event(&mut h, &mut d, Event::Paste(clipboard(vec![shape("z", 0.0)], json!({}))));
    assert_eq!(said(&mut h), [crate::i18n::tr("draw-paste-shown-only")]);
    assert!(d.scene.elements.is_empty());
}

// spec: DRAW-045
#[test]
fn draw_045_fields_of_elbow_arrows_and_old_texts_are_checked() {
    let with = |fields: Value| {
        let mut e = arrow("l", "", "");
        e.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        let pasted = read(&clipboard(vec![e], json!({})), &[]).unwrap();
        pasted.elements[0].extra.clone()
    };
    let segments = json!([{"index": 1, "start": [0, 0], "end": [5, 0]}]);
    let got = with(json!({"fixedSegments": segments, "startIsSpecial": true, "endIsSpecial": null}));
    assert_eq!((&got["fixedSegments"], &got["startIsSpecial"], &got["endIsSpecial"]), (&segments, &json!(true), &Value::Null));
    for bad in [json!(7), json!([{"index": 2, "start": [0, 0], "end": [5, 0]}]), json!([{"index": -1, "start": [0, 0], "end": [5, 0]}]), json!([{"index": 1, "start": [2e7, 0], "end": [5, 0]}])] {
        assert!(!with(json!({"fixedSegments": bad})).contains_key("fixedSegments"), "{bad}");
    }
    let got = with(json!({"startIsSpecial": 1, "endIsSpecial": "x", "font": 20, "rawText": [], "strokeSharpness": "x", "boundElementIds": ["other"]}));
    for key in ["startIsSpecial", "endIsSpecial", "font", "rawText", "strokeSharpness", "boundElementIds"] {
        assert!(!got.contains_key(key), "{key}");
    }
}

// spec: DRAW-045
#[test]
fn draw_045_a_connection_without_a_gap_or_focus_is_pasted_as_it_is_and_one_that_cannot_be_read_is_named() {
    let mut line = arrow("l", "a", "b");
    line["startBinding"] = json!({"elementId": "a", "focus": 0, "gap": null});
    line["endBinding"] = json!({"elementId": "b", "focus": null, "gap": 1, "fixedPoint": [0.5, 0]});
    let text = clipboard(vec![shape("a", 0.0), shape("b", 200.0), line.clone()], json!({}));
    let (_, mut d) = doc(vec![], json!({}));
    assert_eq!(d.paste_text(&text, &[], Pos2::new(300.0, 300.0)), Ok(None), "nothing is left out");
    let pasted: Vec<&Element> = live(&d);
    let id_of = |n: usize| pasted[n].id.as_str();
    let arrow = pasted[2];
    assert_eq!(arrow.extra["startBinding"], json!({"elementId": id_of(0), "focus": 0, "gap": null}));
    assert_eq!(arrow.extra["endBinding"], json!({"elementId": id_of(1), "focus": null, "gap": 1, "fixedPoint": [0.5, 0]}));
    for bad in [json!("wide"), json!([1])] {
        line["startBinding"]["gap"] = bad.clone();
        let read = read(&clipboard(vec![line.clone()], json!({})), &[]).unwrap();
        assert_eq!(read.left_out, LeftOut { bindings: 1, ..Default::default() }, "{bad}");
        assert!(read.left_out.message().is_some() && !read.elements[0].extra.contains_key("startBinding"), "{bad}");
    }
}
