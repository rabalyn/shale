//! Update shapes on made-up devices (SHAPE-017, SHAPE-114 to SHAPE-118): a device is written out as a file holds it, the plan is
//! made, carried out on the data by [`apply`] and planned again.

use super::board::Area;
use super::label::TextLabel;
use super::look::tint;
use super::made_device::{apply, measure, placed};
use super::scale::{scale_of, Scale};
use super::update::*;
use super::{parse, Shape, Side, Way, PORT_SIZE, SMALL_SIZE};
use crate::device_details::ObjectUrl;

/// A made-up shape: its ports as (id, side, label), with `head` above them.
fn shape(head: &str, ports: &[(&str, &str, &str)]) -> Shape {
    let ports: String = ports.iter().map(|(id, side, label)| format!("[[ports]]\nid = \"{id}\"\nkind = \"hdmi\"\ndir = \"both\"\nside = \"{side}\"\nlabel = \"{label}\"\n")).collect();
    parse::shape_file(&format!("format = 1\nname = \"Made Up Box\"\n{head}\n{ports}"), "made/up/box".into()).unwrap().shape
}

/// Two inputs with names of their own (no run) and one output.
fn plain_ports() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![("a", "left", "Desk"), ("b", "left", "Camera"), ("c", "right", "Screen")]
}

fn runs_ports() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![("i1", "left", "Line 1"), ("i2", "left", "Line 2"), ("c", "right", "Screen")]
}

/// The device as the first panel of the branch placed it: white, no full names in the dots, no runs, no picture, no mark; a row of
/// 24 for each port and the texts as written out here.
fn first_panel(shape: &Shape) -> FileDevice {
    let mut file = placed(shape, 1.0);
    file.fill = "#ffffff".into();
    file.picture.clear();
    file.mark.clear();
    file.headings.clear();
    let width = file.body.w;
    let mut rows = [0.0f32; 2];
    for (port, of) in file.ports.iter_mut().zip(&shape.ports) {
        let right = usize::from(of.side == Side::Right);
        rows[right] += 24.0;
        let (x, y) = (file.body.x + if right == 1 { width } else { 0.0 }, file.body.y + 40.0 + rows[right]);
        let dot = port.dot.as_mut().unwrap();
        (dot.area, dot.label.label) = (Area { x: x - 6.0, y: y - 6.0, w: 12.0, h: 12.0 }, None);
        let words = port.text.as_mut().unwrap();
        words.text = of.label.clone();
        let w = measure(&words.text, SMALL_SIZE);
        words.area = Area { x: if right == 1 { x - 12.0 - w } else { x + 12.0 }, y: y - 9.0, w, h: 18.0 };
    }
    file.body.h = 40.0 + rows[0].max(rows[1]) + 16.0;
    file
}

const ALL: Choice = Choice { picture: true, new_ports: true };

fn chosen(file: &FileDevice, shape: &Shape, choice: Choice) -> Plan {
    plan(file, &Now { shape, version: "2", maker: None, maker_url: None, measure: &measure }, choice).unwrap()
}

fn plan_of(file: &FileDevice, shape: &Shape) -> Plan {
    chosen(file, shape, ALL)
}

/// The plan, carried out: and then there is nothing left to do (SHAPE-118).
fn update(file: &FileDevice, shape: &Shape) -> (FileDevice, Plan) {
    let first = plan_of(file, shape);
    let new = apply(file, &first);
    let again = plan_of(&new, shape);
    assert!(again.is_empty(), "a second update changes {:?}", again);
    (new, first)
}

fn dot<'a>(file: &'a FileDevice, id: &str) -> &'a Area {
    &file.ports.iter().find(|p| p.id == id).unwrap().dot.as_ref().unwrap().area
}

fn words<'a>(file: &'a FileDevice, id: &str) -> &'a str {
    &file.ports.iter().find(|p| p.id == id).unwrap().text.as_ref().unwrap().text
}

fn keys_of(file: &FileDevice) -> Vec<usize> {
    let dots = file.ports.iter().filter_map(|p| p.dot.as_ref()).map(|d| d.key);
    let texts = file.ports.iter().filter_map(|p| p.text.as_ref()).chain(&file.name).map(|t| t.key);
    let mut keys: Vec<usize> = dots.chain(texts).collect();
    keys.sort_unstable();
    keys
}

// spec: SHAPE-118
#[test]
fn shape_118_a_device_just_placed_has_nothing_to_update_at_any_scale_and_version() {
    for (way, ports) in [("between", plain_ports()), ("source", runs_ports()), ("both", runs_ports())] {
        let shape = shape(&format!("way = \"{way}\""), &ports);
        for s in [1.0, 0.5, 1.7] {
            let file = placed(&shape, s);
            assert!(!file.picture.is_empty(), "a picture is placed");
            let plan = plan_of(&file, &shape);
            assert_eq!(plan, Plan::default(), "{way} at {s}");
        }
    }
}

// spec: SHAPE-017, SHAPE-115, SHAPE-116
#[test]
fn shape_017_a_device_of_the_first_panel_gets_tint_picture_mark_and_headings_and_keeps_its_parts() {
    let shape = shape("way = \"source\"", &runs_ports());
    let file = first_panel(&shape);
    let (new, plan) = update(&file, &shape);
    assert_eq!(new.fill, tint(Way::Source));
    assert!(!new.picture.is_empty() && new.mark.len() == 1);
    assert_eq!((words(&new, "i1"), words(&new, "i2"), words(&new, "c")), ("1", "2", "Screen (HDMI)"));
    assert_eq!(new.headings.len(), 1);
    assert!(new.headings[0].line.is_some());
    let kept = keys_of(&file);
    assert!(kept.iter().all(|k| keys_of(&new).contains(k)), "every part keeps its key: {:?}", plan.changes);
    assert_eq!(new.label.set, "2");
    assert_eq!(new.ports[0].dot.as_ref().unwrap().label.label.as_deref(), Some("Line 1"));
    assert_eq!(plan.comes_back, [Back::Mark, Back::Picture]);
    for expected in [Difference::Tint, Difference::Headings] {
        assert!(plan.differences.contains(&expected), "{expected:?} in {:?}", plan.differences);
    }
}

// spec: SHAPE-115
#[test]
fn shape_115_what_a_person_made_stays() {
    let shape = shape("way = \"sink\"", &plain_ports());
    // a white a person chose on a device of today, a name and a text of their own
    let mut file = first_panel(&shape);
    file.fill = "#ffc9c9".into();
    file.name.as_mut().unwrap().text = "Stage left".into();
    file.ports[0].text.as_mut().unwrap().text = "Lectern".into();
    file.others.push(Area { x: 130.0, y: 60.0, w: 20.0, h: 10.0 });
    let (new, plan) = update(&file, &shape);
    assert_eq!((new.fill.as_str(), new.name.as_ref().unwrap().text.as_str(), words(&new, "a")), ("#ffc9c9", "Stage left", "Lectern"));
    assert!(!plan.differences.contains(&Difference::Tint));
    assert_eq!(new.others, file.others);
    let mut white = placed(&shape, 1.0);
    white.fill = "#ffffff".into();
    assert_eq!(plan_of(&white, &shape).fill, None, "the mark says this device was tinted: white is the person's");
    // a deleted text does not come back, and neither does a dot whose text is there
    let mut deleted = placed(&shape, 1.0);
    (deleted.name, deleted.ports[0].text, deleted.ports[1].dot) = (None, None, None);
    assert!(plan_of(&deleted, &shape).changes.is_empty());
}

// spec: SHAPE-115
#[test]
fn shape_115_a_renamed_port_takes_the_new_name_only_where_shale_wrote_the_old_one() {
    let was = shape("", &plain_ports());
    let now = shape("", &[("a", "left", "Laptop"), ("b", "left", "Camera"), ("c", "right", "Screen")]);
    let mut ours = placed(&was, 1.0);
    ours.ports[0].text.as_mut().unwrap().text = "Desk (HDMI)".into();
    let (new, plan) = update(&ours, &now);
    assert_eq!(words(&new, "a"), "Laptop (HDMI)");
    assert!(plan.differences.contains(&Difference::PortRenamed { from: "Desk".into(), to: "Laptop".into() }), "{:?}", plan.differences);
    let mut theirs = placed(&was, 1.0);
    theirs.ports[0].text.as_mut().unwrap().text = "Desk by the door".into();
    let (new, plan) = update(&theirs, &now);
    assert_eq!(words(&new, "a"), "Desk by the door");
    assert!(plan.differences.contains(&Difference::TextKept("Desk by the door".into())), "{:?}", plan.differences);
}

// spec: SHAPE-115
#[test]
fn shape_115_a_picture_changed_in_one_stroke_stays_and_one_changed_as_a_whole_keeps_its_colour() {
    let shape = shape("", &plain_ports());
    let now = Shape { picture: crate::shapes::picture_named("display"), ..shape.clone() };
    let mut one = placed(&shape, 1.0);
    one.picture[0].ink.stroke = "#e03131".into();
    let plan = plan_of(&one, &now);
    assert_eq!(plan.differences, [Difference::PictureKept]);
    assert!(plan.is_empty());
    let mut all = placed(&shape, 1.0);
    all.picture.iter_mut().for_each(|s| s.ink.stroke = "#e03131".into());
    let (new, plan) = update(&all, &now);
    assert!(plan.differences.contains(&Difference::PictureChanged));
    assert_eq!(new.picture.len(), now.picture.strokes.len());
    assert!(new.picture.iter().all(|s| s.ink.stroke == "#e03131"));
    let mut bound = placed(&shape, 1.0);
    bound.picture[1].bound = true;
    assert!(plan_of(&bound, &now).is_empty());
}

// spec: SHAPE-116, SHAPE-117
#[test]
fn shape_117_a_gone_port_keeps_dot_and_text_and_a_new_one_moves_no_other_side() {
    let was = shape("", &plain_ports());
    let now = shape("", &[("a", "left", "Desk"), ("d", "left", "Extra"), ("c", "right", "Screen")]);
    let file = placed(&was, 2.0);
    let (new, plan) = update(&file, &now);
    assert!(plan.differences.contains(&Difference::PortGone("Camera".into())), "{:?}", plan.differences);
    assert_eq!(plan.comes_back, [Back::Port("Extra".into())]);
    assert_eq!(words(&new, "b"), "Camera (HDMI)");
    assert!((dot(&new, "b").y - dot(&new, "d").y).abs() >= 24.0 * 2.0 - 0.5, "the new dot and the gone one do not cover each other");
    assert_eq!(dot(&new, "d").w, PORT_SIZE * 2.0, "the new dot has the device's scale");
    assert_eq!(dot(&new, "c"), dot(&file, "c"), "the other side does not move");
    assert!(keys_of(&file).iter().all(|k| keys_of(&new).contains(k)));
    // the gone port is named again, but there is nothing to do
    assert_eq!(plan_of(&new, &now).differences, [Difference::PortGone("Camera".into())]);
}

// spec: SHAPE-115
#[test]
fn shape_115_a_heading_something_is_tied_to_stays() {
    let was = shape("", &runs_ports());
    let now = shape("", &[("c", "right", "Screen")]);
    let mut file = placed(&was, 1.0);
    let heading = file.headings[0].clone();
    assert!(plan_of(&file, &now).changes.iter().any(|c| matches!(c, Change::Remove { .. })), "an untied one goes");
    file.headings[0].bound = true;
    let (new, _) = update(&file, &now);
    assert_eq!(new.headings[0].text.as_ref().map(|t| t.key), heading.text.map(|t| t.key));
    assert_eq!(new.headings[0].line.map(|l| l.0), heading.line.map(|l| l.0));
}

// spec: SHAPE-117
#[test]
fn shape_117_unchanged_sides_keep_dots_a_person_moved_and_a_deleted_heading_stays_deleted() {
    let shape = shape("", &runs_ports());
    let mut moved = placed(&shape, 1.0);
    moved.ports[2].dot.as_mut().unwrap().area.y += 7.0;
    assert_eq!(plan_of(&moved, &shape), Plan::default());
    let mut deleted = placed(&shape, 1.0);
    deleted.headings.clear();
    assert!(plan_of(&deleted, &shape).changes.is_empty());
}

// spec: SHAPE-117
#[test]
fn shape_117_the_box_grows_for_the_picture_away_from_the_ports_and_says_what_it_touches() {
    let shape = shape("", &[("a", "bottom", "In"), ("b", "bottom", "Out")]);
    let mut file = placed(&shape, 1.0);
    let room = file.body;
    // the box as it was before pictures: too low for one
    file.picture.clear();
    file.body.h = 81.0;
    file.body.y = room.y + room.h - 81.0;
    for port in &mut file.ports {
        port.dot.as_mut().unwrap().area.y = file.body.y + 81.0 - 6.0;
        port.text.as_mut().unwrap().area.y = file.body.y + 81.0 - 28.0;
    }
    file.name.as_mut().unwrap().area.y = file.body.y + 16.0;
    let grown = plan_of(&file, &shape);
    let body = grown.body.expect("grows");
    assert!(body.y < file.body.y, "upward: the ports are at the bottom");
    assert_eq!(body.y + body.h, file.body.y + file.body.h);
    assert!(grown.differences.contains(&Difference::Larger([0.0, file.body.y - body.y, 0.0, 0.0])), "{:?}", grown.differences);
    let without = chosen(&file, &shape, Choice { picture: false, ..ALL });
    assert!(without.body.is_none() && without.changes.iter().all(|c| !matches!(c, Change::AddStroke { part: TextLabel::Picture, .. })), "{without:?}");
    update(&file, &shape);
}

// spec: SHAPE-117
#[test]
fn shape_117_touching_is_judged_against_what_the_other_devices_will_be_and_a_frame_is_said() {
    let at = |x: f32, y: f32| Area { x, y, w: 100.0, h: 100.0 };
    let still = |a| Step { was: a, will: a };
    let mine = Step { was: at(0.0, 0.0), will: Area { w: 130.0, ..at(0.0, 0.0) } };
    // the other grows towards this one: neither box of before meets the box of after of the other alone
    let other = Step { was: at(150.0, 0.0), will: Area { x: 120.0, w: 130.0, ..at(0.0, 0.0) } };
    assert_eq!(new_touches(mine, &[still(at(500.0, 0.0)), other], None), [Difference::Touches(vec![1])]);
    assert!(new_touches(mine, &[still(other.was), still(at(50.0, 0.0))], None).is_empty(), "what was touched before is not new");
    let frame = Area { x: -10.0, y: -10.0, w: 130.0, h: 130.0 };
    assert_eq!(new_touches(mine, &[], Some(frame)), [Difference::LeavesFrame]);
    assert!(new_touches(mine, &[], Some(Area { w: 400.0, ..frame })).is_empty());
    assert!(new_touches(still(at(50.0, 0.0)), &[], Some(frame)).is_empty(), "over the edge already and not growing");
}

// spec: SHAPE-116, SHAPE-117
#[test]
fn shape_116_without_new_ports_nothing_is_added_and_the_rest_is_done() {
    let was = shape("way = \"sink\"", &plain_ports());
    let now = shape("way = \"sink\"", &[("a", "left", "Laptop"), ("b", "left", "Camera"), ("d", "left", "Extra"), ("c", "right", "Screen")]);
    let mut file = placed(&was, 1.0);
    file.locked = true;
    let with = chosen(&file, &now, ALL);
    assert!(with.locked && with.comes_back == [Back::Port("Extra".into())], "{with:?}");
    let choice = Choice { new_ports: false, ..ALL };
    let without = chosen(&file, &now, choice);
    assert!(without.comes_back.is_empty() && without.body.is_none(), "{without:?}");
    assert!(without.changes.iter().all(|c| matches!(c, Change::Relabel { .. } | Change::Text { .. })), "{without:?}");
    assert!(chosen(&apply(&file, &without), &now, choice).is_empty());
}

// spec: SHAPE-117
#[test]
fn shape_117_moved_ports_are_counted_and_those_with_a_cable() {
    let shape = shape("", &runs_ports());
    let mut file = first_panel(&shape);
    file.ports[0].dot.as_mut().unwrap().cabled = true;
    let plan = plan_of(&file, &shape);
    let puts = plan.changes.iter().filter(|c| matches!(c, Change::Put { .. })).count();
    assert!(plan.differences.contains(&Difference::PortsMoved { moved: puts, cabled: 1 }), "{puts}: {:?}", plan.differences);
}

/// The device resized freely: places grow by `x` and `y` from the top left, sizes by the smaller of the two.
fn stretched(file: &FileDevice, x: f32, y: f32) -> FileDevice {
    let (body, k) = (file.body, x.min(y));
    let to = |a: Area| {
        let [cx, cy] = [a.x + a.w / 2.0 - body.x, a.y + a.h / 2.0 - body.y];
        Area { x: body.x + cx * x - a.w * k / 2.0, y: body.y + cy * y - a.h * k / 2.0, w: a.w * k, h: a.h * k }
    };
    let mut new = file.clone();
    new.body = Area { w: body.w * x, h: body.h * y, ..body };
    for text in new.ports.iter_mut().filter_map(|p| p.text.as_mut()).chain(new.headings.iter_mut().filter_map(|h| h.text.as_mut())).chain(new.name.as_mut()) {
        (text.area, text.size) = (to(text.area), text.size * k);
    }
    new.ports.iter_mut().filter_map(|p| p.dot.as_mut()).for_each(|d| d.area = to(d.area));
    new.headings.iter_mut().filter_map(|h| h.line.as_mut()).for_each(|l| l.1 = Area { w: l.1.w * x, ..to(l.1) });
    for stroke in new.picture.iter_mut().chain(&mut new.mark) {
        let point = |p: [f32; 2]| [body.x + (p[0] - body.x) * k, body.y + (p[1] - body.y) * k];
        stroke.form = match &stroke.form {
            Form::Rect(a) => Form::Rect(Area { x: point([a.x, a.y])[0], y: point([a.x, a.y])[1], w: a.w * k, h: a.h * k }),
            Form::Ellipse(a) => Form::Ellipse(Area { x: point([a.x, a.y])[0], y: point([a.x, a.y])[1], w: a.w * k, h: a.h * k }),
            Form::Line(points) => Form::Line(points.iter().map(|&p| point(p)).collect()),
        };
    }
    new
}

/// The states a device of an earlier version can be in (design note), placed from the shape of then.
fn earlier_states(shape: &Shape) -> Vec<(&'static str, FileDevice)> {
    let today = placed(shape, 1.0);
    let white = |mut file: FileDevice| {
        file.fill = "#ffffff".into();
        file.picture.clear();
        file.mark.clear();
        file
    };
    let mut some_lines = white(today.clone());
    some_lines.headings.iter_mut().skip(1).for_each(|h| h.line = None);
    let mut wide = today.clone();
    let grown = stretched(&today, 1.0, 1.0);
    wide.picture = grown.picture;
    for stroke in &mut wide.picture {
        stroke.form = match &stroke.form {
            Form::Rect(a) => Form::Rect(Area { w: a.w * 1.5, h: a.h * 1.5, ..*a }),
            Form::Ellipse(a) => Form::Ellipse(Area { w: a.w * 1.5, h: a.h * 1.5, ..*a }),
            Form::Line(points) => Form::Line(points.clone()),
        };
    }
    vec![("first panel", first_panel(shape)), ("some lines", some_lines), ("white", white(today.clone())), ("wide picture", wide), ("today", today)]
}

// spec: SHAPE-116, SHAPE-118
#[test]
fn shape_118_a_second_update_finds_nothing_for_every_earlier_state_choice_and_size() {
    let was: Vec<(&str, &str, &str)> = vec![("i1", "left", "Line 1"), ("i2", "left", "Line 2"), ("old", "left", "Desk"), ("c", "right", "Screen"), ("t", "top", "Power")];
    let now = vec![("i1", "left", "Line 1"), ("i2", "left", "Line 2"), ("i3", "left", "Line 3"), ("c", "right", "Display"), ("t", "top", "Power"), ("u", "bottom", "Ground")];
    let right = (shape("way = \"sink\"", &[("c", "right", "Screen")]), shape("way = \"sink\"", &[("c", "right", "A screen with a very long name on it"), ("d", "right", "Two")]));
    let under = (shape("way = \"source\"", &[("a", "bottom", "In")]), shape("way = \"source\"", &[("a", "bottom", "The input of the whole thing"), ("b", "bottom", "Out")]));
    let shapes = [(shape("way = \"source\"", &was), shape("way = \"between\"", &now)), (shape("way = \"sink\"", &runs_ports()), shape("way = \"sink\"", &runs_ports())), right, under];
    let mut cases = 0;
    for (then, today) in &shapes {
        for (state, file) in earlier_states(then) {
            for (x, y) in [(1.0, 1.0), (0.37, 0.37), (2.4, 2.4), (1.6, 1.0), (0.5, 0.9)] {
                let file = stretched(&file, x, y);
                for (picture, new_ports) in [(true, true), (true, false), (false, true), (false, false)] {
                    let choice = Choice { picture, new_ports };
                    let first = chosen(&file, today, choice);
                    let again = chosen(&apply(&file, &first), today, choice);
                    assert!(again.is_empty(), "{state} at {x} by {y}, {choice:?}: {:?}", again);
                    cases += 1;
                }
            }
        }
    }
    assert_eq!(cases, 400);
}

// spec: SHAPE-114
#[test]
fn shape_114_the_scale_is_read_from_the_dots_else_from_the_texts_and_a_stretch_is_marked() {
    let body = Area { x: 0.0, y: 0.0, w: 200.0, h: 200.0 };
    let dot = |x: f32, y: f32, d: f32| Area { x: x - d / 2.0, y: y - d / 2.0, w: d, h: d };
    assert_eq!(scale_of(body, &[dot(0.0, 48.0, 24.0), dot(0.0, 96.0, 24.0)], &[]), Some(Scale::One(2.0)));
    assert_eq!(scale_of(body, &[dot(0.0, 48.0, 12.0), dot(0.0, 89.0, 12.0)], &[]), Some(Scale::Free(1.0)));
    // one dot a person made larger is outvoted
    assert_eq!(scale_of(body, &[dot(0.0, 24.0, 12.0), dot(0.0, 48.0, 12.0), dot(200.0, 48.0, 30.0)], &[]), Some(Scale::One(1.0)));
    assert_eq!(scale_of(body, &[], &[(30.0, 20.0), (21.0, 14.0)]), Some(Scale::One(1.5)));
    assert_eq!(scale_of(body, &[], &[]), None);
    assert_eq!(scale_of(body, &[dot(0.0, 24.0, 12.0), dot(0.0, 48.0, 30.0)], &[]), None);
}

// spec: SHAPE-114
#[test]
fn shape_114_a_device_that_cannot_be_told_stays_with_its_reason() {
    let shape = shape("", &plain_ports());
    let now = Now { shape: &shape, version: "2", maker: None, maker_url: None, measure: &measure };
    let why = |file: &FileDevice| plan(file, &now, ALL).unwrap_err();
    let good = placed(&shape, 1.0);
    assert_eq!(why(&FileDevice { damaged: true, ..good.clone() }), Stays::Damaged);
    assert_eq!(why(&FileDevice { turned: true, ..good.clone() }), Stays::Turned);
    let mut twice = good.clone();
    twice.ports.push(twice.ports[0].clone());
    assert_eq!(why(&twice), Stays::Damaged);
    let mut bare = good.clone();
    (bare.name, bare.ports) = (None, Vec::new());
    assert_eq!(why(&bare), Stays::NoScale);
    let many = FileDevice { others: vec![good.body; 100_000], ..good };
    assert_eq!(why(&many), Stays::TooMany);
}

/// Whether two boxes overlap by more than a touch.
fn over(a: Area, b: Area) -> bool {
    a.x + 0.6 < b.x + b.w && b.x + 0.6 < a.x + a.w && a.y + 0.6 < b.y + b.h && b.y + 0.6 < a.y + a.h
}

/// Texts, dots and person's things with the key that names them.
fn boxes(file: &FileDevice) -> Vec<(usize, bool, Area)> {
    let ports = file.ports.iter().filter_map(|p| p.text.as_ref()).chain(file.headings.iter().filter_map(|h| h.text.as_ref()));
    let texts = ports.chain(&file.name).chain(&file.article).map(|t| (t.key, true, t.area));
    let dots = file.ports.iter().filter_map(|p| p.dot.as_ref()).map(|d| (d.key, false, d.area));
    let others = file.others.iter().enumerate().map(|(i, a)| (90_000 + i, false, *a));
    texts.chain(dots).chain(others).collect()
}

fn words_of(file: &FileDevice, key: usize) -> Option<&str> {
    let texts = file.ports.iter().filter_map(|p| p.text.as_ref()).chain(file.headings.iter().filter_map(|h| h.text.as_ref()));
    texts.chain(&file.name).chain(&file.article).find(|t| t.key == key).map(|t| t.text.as_str())
}

/// No text has come to cover another text, a dot or a thing of the person's, or to leave the body.
fn assert_clear(before: &FileDevice, after: &FileDevice) {
    let was = boxes(before);
    let find = |key| was.iter().find(|b| b.0 == key).map(|b| b.2);
    let inside = |body: Area, a: Area| a.x >= body.x - 0.6 && a.y >= body.y - 0.6 && a.x + a.w <= body.x + body.w + 0.6 && a.y + a.h <= body.y + body.h + 0.6;
    let now = boxes(after);
    for &(key, text, area) in &now {
        if !text {
            continue;
        }
        assert!(inside(after.body, area) || find(key).is_some_and(|w| !inside(before.body, w)), "text {key} {:?} leaves the body: {area:?} of {:?}", words_of(after, key), after.body);
        for &(other, _, b) in now.iter().filter(|o| o.0 != key) {
            let covered = matches!((find(key), find(other)), (Some(a), Some(b)) if over(a, b));
            assert!(!over(area, b) || covered, "text {key} covers {other}: {area:?} on {b:?}");
        }
    }
}

// spec: SHAPE-117
#[test]
fn shape_117_the_mark_goes_with_the_corner_the_box_grows_from() {
    let was = shape("way = \"sink\"", &[("c", "right", "Screen")]);
    let now = shape("way = \"sink\"", &[("c", "right", "A screen with a very long name on it indeed, longer than the box was")]);
    let mut file = placed(&was, 2.0);
    for red in [false, true] {
        file.mark[0].ink.stroke = if red { "#e03131".into() } else { "#1e1e1e".into() };
        file.mark[0].bound = red;
        let (new, plan) = update(&file, &now);
        let body = plan.body.expect("grows");
        assert!(body.x < file.body.x, "leftward: the ports are on the right");
        let corner = |f: &FileDevice| match &f.mark[0].form {
            Form::Rect(a) | Form::Ellipse(a) => [a.x - f.body.x, a.y - f.body.y],
            Form::Line(points) => [points[0][0] - f.body.x, points[0][1] - f.body.y],
        };
        assert_eq!(corner(&new), corner(&file), "red {red}");
        assert_eq!(new.mark[0].ink, file.mark[0].ink);
    }
}

// spec: SHAPE-117
#[test]
fn shape_117_a_longer_name_on_a_side_that_stays_covers_nothing() {
    for side in ["top", "bottom", "left"] {
        let was = shape("", &[("a", side, "In"), ("b", side, "Out")]);
        let now = shape("", &[("a", side, "A very long name for an input"), ("b", side, "Out")]);
        for s in [1.0, 0.37] {
            let file = placed(&was, s);
            let (new, plan) = update(&file, &now);
            assert_eq!(words(&new, "a"), "A very long name for an input (HDMI)", "{side}");
            assert_clear(&file, &new);
            assert!(!plan.differences.iter().any(|d| matches!(d, Difference::Crowded(_))));
        }
    }
}

// spec: SHAPE-115, SHAPE-117
#[test]
fn shape_117_a_persons_long_words_on_a_side_laid_out_anew_cover_nothing() {
    let was = shape("", &[("a", "top", "In"), ("b", "top", "Out")]);
    let now = shape("", &[("a", "top", "In"), ("b", "top", "Out"), ("c", "top", "Aux")]);
    let mut file = placed(&was, 1.0);
    // long enough to reach the port that comes beside it, which makes the side lay out anew for it
    let words_of_a_person = "what the person calls this one input here";
    let text = file.ports[0].text.as_mut().unwrap();
    text.text = words_of_a_person.into();
    let width = measure(words_of_a_person, SMALL_SIZE);
    (text.area.x, text.area.w) = (text.area.x + (text.area.w - width) / 2.0, width);
    let (new, _) = update(&file, &now);
    assert_eq!(words(&new, "a"), words_of_a_person);
    let a = new.ports[0].text.as_ref().unwrap().area;
    for id in ["b", "c"] {
        let other = new.ports.iter().find(|p| p.id == id).unwrap().text.as_ref().unwrap().area;
        assert!(!over(a, other), "{a:?} on {other:?}");
    }
}

// spec: SHAPE-117
#[test]
fn shape_117_a_text_that_cannot_be_kept_clear_keeps_its_words() {
    let was = shape("", &[("a", "left", "In")]);
    let now = shape("", &[("a", "left", "A very long name for an input")]);
    let mut file = placed(&was, 1.0);
    // a thing of the person's beside the text, wherever the port is laid out: the longer name would lie on it
    let text = file.ports[0].text.as_ref().unwrap().area;
    file.others.push(Area { x: text.x + text.w + 4.0, y: file.body.y, w: 400.0, h: 400.0 });
    let (new, plan) = update(&file, &now);
    assert_eq!(words(&new, "a"), "In (HDMI)");
    assert!(plan.differences.contains(&Difference::TextKept("In (HDMI)".into())), "{:?}", plan.differences);
    assert_clear(&file, &new);
}

// spec: SHAPE-117
#[test]
fn shape_117_a_shape_without_a_picture_grows_no_box() {
    static NONE: super::picture::Picture = super::picture::Picture { name: "none", strokes: &[] };
    let was = shape("", &[("a", "bottom", "In")]);
    let now = Shape { picture: &NONE, ..was.clone() };
    let mut file = placed(&was, 1.0);
    let plan = plan_of(&file, &now);
    assert_eq!(plan.differences, [Difference::PictureKept]);
    assert!(plan.is_empty(), "{plan:?}");
    file.picture.clear();
    file.body.h -= 40.0;
    file.body.y += 40.0;
    file.name.as_mut().unwrap().area.y += 40.0;
    assert_eq!(plan_of(&file, &now).body, None);
}

// spec: SHAPE-117
#[test]
fn shape_117_a_picture_that_stays_is_said_when_things_come_over_it_or_it_has_no_room() {
    let was = shape("", &[("a", "left", "In")]);
    let ports: Vec<(String, String)> = ('a'..='n').map(|c| (format!("p{c}"), format!("A long port name {c}"))).collect();
    let mut many: Vec<(&str, &str, &str)> = ports.iter().map(|(id, l)| (id.as_str(), "left", l.as_str())).collect();
    many.push(("a", "left", "In"));
    let now = shape("", &many);
    let mut file = placed(&was, 1.0);
    let without = chosen(&file, &now, Choice { picture: false, ..ALL });
    assert!(without.differences.contains(&Difference::PictureCovered), "{:?}", without.differences);
    assert!(!plan_of(&file, &was).differences.contains(&Difference::PictureCovered));
    file.picture[0].ink.stroke = "#e03131".into();
    let kept = plan_of(&file, &now);
    assert!(kept.differences.contains(&Difference::PictureCovered), "{:?}", kept.differences);
    // a thing of the person's fills the box and all around it
    let mut full = placed(&was, 1.0);
    full.others.push(Area { x: -5000.0, y: -5000.0, w: 10000.0, h: 10000.0 });
    let plan = plan_of(&full, &was);
    assert!(plan.differences.contains(&Difference::PictureNoRoom), "{:?}", plan.differences);
    assert!(plan.changes.is_empty());
}

// spec: SHAPE-117
#[test]
fn shape_117_a_port_that_stays_covered_is_named_by_its_name() {
    let was = shape("", &plain_ports());
    let now = shape("", &[("z", "left", "Extra"), ("a", "left", "Desk"), ("b", "left", "Camera"), ("c", "right", "Screen")]);
    let mut file = placed(&was, 1.0);
    file.others.push(file.body);
    let plan = plan_of(&file, &now);
    assert!(plan.differences.contains(&Difference::Crowded("Desk".into())), "{:?}", plan.differences);
}

// spec: SHAPE-114
#[test]
fn shape_114_hostile_sizes_are_refused_and_never_make_a_place_that_cannot_be_drawn() {
    let shape = shape("way = \"sink\"", &plain_ports());
    let now = Now { shape: &shape, version: "2", maker: None, maker_url: None, measure: &measure };
    let good = placed(&shape, 1.0);
    for size in [0.0, 1e-30, 1e-3, 1e5, 1e30, f32::INFINITY, f32::NAN, -12.0] {
        let mut file = good.clone();
        file.ports.iter_mut().filter_map(|p| p.dot.as_mut()).for_each(|d| (d.area.w, d.area.h) = (size, size));
        let refused = plan(&file, &now, ALL);
        assert!(matches!(refused, Err(Stays::NoScale | Stays::OutOfReach)), "dots of {size}: {refused:?}");
        let mut body = good.clone();
        body.body.w = size;
        if size < 0.0 || !size.is_finite() || size > 1e7 {
            assert_eq!(plan(&body, &now, ALL), Err(Stays::OutOfReach), "body of {size}");
        }
    }
    for bad in [f32::NAN, f32::INFINITY, 1e30] {
        let mut stroke = good.clone();
        stroke.picture[0].form = Form::Line(vec![[0.0, 0.0], [bad, 5.0], [9.0, 9.0]]);
        assert_eq!(plan(&stroke, &now, ALL), Err(Stays::OutOfReach), "a corner at {bad}");
        let mut sized = good.clone();
        sized.name.as_mut().unwrap().size = bad;
        assert_eq!(plan(&sized, &now, ALL), Err(Stays::OutOfReach), "a text of size {bad}");
    }
    let mut far = good;
    far.others.push(Area { x: f32::NAN, y: 0.0, w: 1.0, h: 1.0 });
    assert_eq!(plan(&far, &now, ALL), Err(Stays::OutOfReach));
}

/// A seeded source of made-up choices.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (self.0 >> 33) as usize % n
    }

    fn one<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

const SIDES: [&str; 4] = ["left", "right", "top", "bottom"];
const LABELS: [&str; 6] = ["In", "Out", "Line 1", "Line 2", "A rather long name of a port", "Aux"];

fn made_up_ports(dice: &mut Dice) -> Vec<(String, &'static str, &'static str)> {
    let only = (dice.below(3) == 0).then(|| dice.one(&SIDES));
    (0..1 + dice.below(5)).map(|i| (format!("p{i}"), only.unwrap_or_else(|| dice.one(&SIDES)), dice.one(&LABELS))).collect()
}

fn made_up_shape(ports: &[(String, &str, &str)], dice: &mut Dice) -> Shape {
    let way = dice.one(&["source", "sink", "between", "support", "both"]);
    let ports: Vec<(&str, &str, &str)> = ports.iter().map(|(a, b, c)| (a.as_str(), *b, *c)).collect();
    shape(&format!("way = \"{way}\""), &ports)
}

/// The shape a little later: ports renamed, taken away and added.
fn later(ports: &[(String, &'static str, &'static str)], dice: &mut Dice) -> Vec<(String, &'static str, &'static str)> {
    let mut new: Vec<_> = ports.iter().filter(|_| dice.below(8) != 0).cloned().collect();
    for port in &mut new {
        if dice.below(3) == 0 {
            port.2 = dice.one(&LABELS);
        }
    }
    if dice.below(3) == 0 || new.is_empty() {
        new.push(("new".into(), dice.one(&SIDES), dice.one(&LABELS)));
    }
    new
}

/// What a person may do to a placed device; the keys of the texts and the strokes that are theirs from then on.
fn touched(file: &mut FileDevice, dice: &mut Dice) -> Vec<usize> {
    let mut theirs = Vec::new();
    for port in &mut file.ports {
        match dice.below(8) {
            0 => port.text = None,
            1 => (port.dot, port.text) = (None, None),
            2 => {
                if let Some(text) = &mut port.text {
                    let words = format!("mine {}", dice.below(1000));
                    text.text = words;
                    theirs.push(text.key);
                }
            }
            _ => {}
        }
    }
    if let (0, Some(stroke)) = (dice.below(4), file.picture.first_mut()) {
        stroke.ink.stroke = "#e03131".into();
        theirs.extend(file.picture.iter().map(|s| s.key));
    }
    theirs
}

// spec: SHAPE-115, SHAPE-116, SHAPE-118
#[test]
fn shape_116_made_up_devices_keep_the_persons_things_their_ids_and_dots_and_are_done_after_one_update() {
    for seed in 0..400u64 {
        let mut dice = Dice(seed.wrapping_mul(2_654_435_761) + 1);
        let ports = made_up_ports(&mut dice);
        let was = made_up_shape(&ports, &mut dice);
        let next = later(&ports, &mut dice);
        let now = made_up_shape(&next, &mut dice);
        let mut file = placed(&was, dice.one(&[0.37, 0.8, 1.0, 1.9, 6.0]));
        let theirs = touched(&mut file, &mut dice);
        let (x, y) = dice.one(&[(1.0, 1.0), (1.0, 1.0), (1.4, 1.0), (1.0, 1.3)]);
        file = stretched(&file, x, y);
        let choice = Choice { picture: dice.below(2) == 0, new_ports: dice.below(2) == 0 };
        let Ok(first) = plan(&file, &Now { shape: &now, version: "2", maker: None, maker_url: None, measure: &measure }, choice) else { continue };
        for change in &first.changes {
            match change {
                Change::Text { key, text, .. } if theirs.contains(key) => assert!(text.starts_with("mine "), "seed {seed}: {change:?}"),
                Change::Draw { key, .. } | Change::Remove { key } => assert!(!theirs.contains(key), "seed {seed}: {change:?}"),
                _ => {}
            }
        }
        let new = apply(&file, &first);
        eprintln!("seed {seed} scale {} stretch {x} {y} theirs {theirs:?}", new.body.w);
        if std::env::var("SEED").is_ok_and(|v| v == seed.to_string()) {
            eprintln!("file {:?}\nnow {:?}\nplan {first:?}\nnew {:?}", file, now.ports.iter().map(|p| (&p.id, p.side, &p.label)).collect::<Vec<_>>(), new);
        }
        let kept = keys_of(&file);
        assert!(kept.iter().all(|k| keys_of(&new).contains(k)), "seed {seed}: a part is lost");
        let again = chosen(&new, &now, choice);
        assert!(again.is_empty(), "seed {seed}: {again:?} after {first:?}");
        if !first.differences.iter().any(|d| matches!(d, Difference::Crowded(_))) {
            assert_clear(&file, &new);
        }
    }
}

/// What an update of `file` to `shape` does when the library names `maker` at `url`.
fn by_maker(file: &FileDevice, shape: &Shape, maker: &str, url: Option<&str>) -> Plan {
    plan(file, &Now { shape, version: "2", maker: Some(maker), maker_url: url, measure: &measure }, ALL).unwrap()
}

// spec: SHAPE-111, SHAPE-118
#[test]
fn shape_118_the_maker_of_the_library_is_taken_over_also_when_it_names_none() {
    let shape = shape("", &plain_ports());
    let good = placed(&shape, 1.0);
    let url = "https://maker.example";
    for (maker, url) in [("Made Maker", Some(url)), ("Made Maker", None), ("", None)] {
        // a device placed before the keys existed: nothing else differs
        let plan = by_maker(&good, &shape, maker, url);
        assert_eq!(plan.differences, [Difference::Maker { from: None, to: maker.into(), url: url.map(str::to_string), only: true }]);
        assert!(plan.changes.is_empty() && plan.body.is_none() && plan.fill.is_none(), "{plan:?}");
        let new = apply(&good, &plan);
        assert_eq!((new.label.maker.as_deref(), new.label.maker_url.as_deref()), (Some(maker), url));
        assert!(by_maker(&new, &shape, maker, url).is_empty(), "a second update finds nothing");
    }
    // the library no longer names anybody: the old name and address go
    let named = apply(&good, &by_maker(&good, &shape, "Made Maker", Some(url)));
    let new = apply(&named, &by_maker(&named, &shape, "", None));
    assert_eq!((new.label.maker.as_deref(), new.label.maker_url), (Some(""), None));
    // only the address differs
    assert_eq!(by_maker(&named, &shape, "Made Maker", None).differences, [Difference::Maker { from: Some("Made Maker".into()), to: "Made Maker".into(), url: None, only: true }]);
    // with another change the maker is not said to be the only one
    let both = by_maker(&first_panel(&shape), &shape, "Made Maker", None);
    assert!(!both.changes.is_empty() && both.differences.contains(&Difference::Maker { from: None, to: "Made Maker".into(), url: None, only: false }), "{both:?}");
    // a caller that names no maker leaves the label's
    assert!(chosen(&named, &shape, ALL).is_empty());
}

// spec: SHAPE-083
#[test]
fn shape_083_a_port_linked_to_an_object_has_nothing_to_update() {
    let shape = shape("", &plain_ports());
    let mut file = placed(&shape, 1.0);
    let url = ObjectUrl::parse("https://inventory.example/dcim/interfaces/4/").unwrap();
    file.ports[0].dot.as_mut().unwrap().label.object = Some(url);
    assert!(plan_of(&file, &shape).is_empty(), "{:?}", plan_of(&file, &shape));
}
