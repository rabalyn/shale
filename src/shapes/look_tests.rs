//! The picture of a shape (SHAPE-012, SHAPE-029). A text is as wide as its letters times 0.6 of the size: the rules hold for any widths.

use super::look::{look, look_before_room, port_text, Label, Look, MARK_REACH, PORT_SIZE};
use super::model::Way;
use super::model::{Body, Shape, Side};
use super::parse::shape_file;
use super::shipped_tests::shipped;

fn measure(text: &str, size: f32) -> f32 {
    text.chars().count() as f32 * size * 0.6
}

/// A shape with the ports `(id, kind, side, label)` and the extra lines of `more` in each port.
fn shape(head: &str, ports: &[(String, &str, &str, String, &str)]) -> Shape {
    let ports: String = ports.iter().map(|(id, kind, side, label, more)| format!("[[ports]]\nid = \"{id}\"\nkind = \"{kind}\"\ndir = \"both\"\nside = \"{side}\"\nlabel = \"{label}\"\n{more}\n")).collect();
    shape_file(&format!("format = 1\nname = \"Big One\"\n{head}\n{ports}"), "a/b/c".into()).unwrap().shape
}

fn many(side: &'static str, n: usize, label: &str) -> Vec<(String, &'static str, &'static str, String, &'static str)> {
    (0..n).map(|i| (format!("{side}-{i}"), "hdmi", side, format!("{label} {i}"), "")).collect()
}

fn labels(look: &Look) -> Vec<&Label> {
    std::iter::once(&look.name).chain(&look.article).chain(look.ports.iter().map(|p| &p.label)).chain(look.headings.iter().map(|h| &h.label)).collect()
}

fn assert_apart_and_inside(look: &Look) {
    let all = labels(look);
    for (i, a) in all.iter().enumerate() {
        assert!(a.x >= 0.0 && a.y >= 0.0 && a.x + a.width <= look.width && a.y + a.height <= look.height, "{a:?} leaves the body {} x {}", look.width, look.height);
        for b in &all[i + 1..] {
            assert!(!(a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height), "{a:?} covers {b:?}");
        }
    }
}

// spec: SHAPE-012
#[test]
fn shape_012_forty_ports_on_a_side_and_long_labels_never_overlap() {
    let long = "A rather long label of a port that goes on and on".to_string();
    let mut ports = many("left", 40, &long);
    ports.extend(many("right", 3, &long));
    ports.extend(many("top", 8, &long));
    ports.extend(many("bottom", 12, "x"));
    let s = shape("", &ports);
    let l = look(&s, Some("60-1525-03"), &measure);
    assert_apart_and_inside(&l);
    assert_eq!(l.ports.len(), 63);
    assert!(l.height > 40.0 * 24.0 && l.height < 40.0 * 24.0 + 200.0, "{}", l.height);
    let few = look(&shape("", &many("left", 2, "in")), None, &measure);
    assert!(few.height < l.height && few.width < l.width, "the size follows from the ports and the texts");
    assert_apart_and_inside(&few);
}

// spec: SHAPE-012
#[test]
fn shape_012_name_on_top_article_below_ports_along_their_sides_in_file_order_and_the_same_again() {
    let mut ports = many("left", 3, "in");
    ports.extend(many("right", 2, "out"));
    ports.extend(many("bottom", 2, "lan"));
    let s = shape("body = \"rack-1u\"", &ports);
    let l = look(&s, Some("A-1"), &measure);
    assert_eq!(l, look(&s, Some("A-1"), &measure));
    let article = l.article.as_ref().unwrap();
    assert!(l.name.y < article.y && article.text == "A-1" && l.name.text == "Big One");
    assert_eq!(l.body, Body::Rack1u);
    let of = |side: Side| l.ports.iter().filter(move |p| p.side == side);
    assert!(of(Side::Left).all(|p| p.x == 0.0) && of(Side::Right).all(|p| p.x == l.width) && of(Side::Bottom).all(|p| p.y == l.height));
    let ys: Vec<f32> = of(Side::Left).map(|p| p.y).collect();
    assert!(ys.windows(2).all(|w| w[0] < w[1]), "{ys:?}");
    let xs: Vec<f32> = of(Side::Bottom).map(|p| p.x).collect();
    assert!(xs[0] < xs[1], "{xs:?}");
    assert!(look(&s, None, &measure).article.is_none());
    assert!(l.width >= 360.0, "a rack body is wide");
}

// spec: SHAPE-012
#[test]
fn shape_012_a_port_with_a_free_position_sits_there_and_its_text_covers_nothing() {
    let mut ports = many("left", 1, "in");
    ports.push(("a".into(), "usb", "top", "a long text at a free place".into(), "at = [0.5, 0.5]"));
    ports.push(("b".into(), "usb", "top", "a second long text just beside".into(), "at = [0.7, 0.5]"));
    let l = look(&shape("", &ports), None, &measure);
    let a = &l.ports[1];
    assert_eq!((a.x, a.y), (l.width * 0.5, l.height * 0.5));
    assert_apart_and_inside(&l);
    // two at one place cannot be told apart by any size
    let same = vec![("a".into(), "usb", "top", "one".into(), "at = [0.5, 0.5]"), ("b".into(), "usb", "top", "two".into(), "at = [0.5, 0.5]")];
    let l = look(&shape("", &same), None, &measure);
    assert_eq!(l.width, 160.0);
}

// spec: SHAPE-029
#[test]
fn shape_029_every_port_says_its_type_once() {
    let text = |kind: &str, label: &str, more: &str| {
        let s = shape("", &[("p".into(), Box::leak(kind.to_string().into_boxed_str()), "left", label.into(), Box::leak(more.to_string().into_boxed_str()))]);
        port_text(&s.ports[0])
    };
    assert_eq!(text("hdmi", "HDMI in", ""), "HDMI in");
    assert_eq!(text("hdmi", "HDMI1", ""), "HDMI1");
    assert_eq!(text("hdmi", "Input 1", ""), "Input 1 (HDMI)");
    assert_eq!(text("rs232", "RS-232", "modes = [\"ir\"]"), "RS-232 (IR)");
    assert_eq!(text("ethernet", "LAN", ""), "LAN");
    assert_eq!(text("ir", "Wired remote", ""), "Wired remote (IR)");
    assert_eq!(text("dtp", "DTP out", "modes = [\"xtp\", \"hdbaset\"]"), "DTP out (XTP/HDBaseT)");
    assert_eq!(text("dtp", "DTP/XTP/HDBT out", "modes = [\"xtp\", \"hdbaset\"]"), "DTP/XTP/HDBT out");
    assert_eq!(text("other", "Thing", ""), "Thing");
    assert_eq!(text("quantum", "Link", ""), "Link (quantum)");
}

// spec: SHAPE-013
#[test]
fn shape_013_a_port_keeps_its_id_and_text_when_the_file_reorders_the_ports() {
    let mut ports = many("left", 3, "in");
    let before = look(&shape("", &ports), None, &measure);
    ports.reverse();
    let after = look(&shape("", &ports), None, &measure);
    for p in &before.ports {
        let same = after.ports.iter().find(|q| q.id == p.id).expect("the id stays");
        assert_eq!((&same.label.text, same.side), (&p.label.text, p.side));
    }
    assert_eq!(after.ports[0].id, "left-2", "the places follow the file order");
}

/// `(kind, side, label, more)` for each port, with the ids `p0`, `p1`, ...
fn of(ports: &[(&'static str, &'static str, &str, &'static str)]) -> Shape {
    let ports: Vec<_> = ports.iter().enumerate().map(|(i, (kind, side, label, more))| (format!("p{i}"), *kind, *side, label.to_string(), *more)).collect();
    shape("", &ports)
}

/// What stands at the ports and the headings.
fn said_of(look: &Look) -> (Vec<&str>, Vec<&str>) {
    (look.ports.iter().map(|p| p.label.text.as_str()).collect(), look.headings.iter().map(|h| h.label.text.as_str()).collect())
}

fn row_of(kind: &'static str, labels: &[&str]) -> Shape {
    of(&labels.iter().map(|l| (kind, "bottom", *l, "")).collect::<Vec<_>>())
}

// spec: SHAPE-102
#[test]
fn shape_102_a_run_of_alike_ports_has_one_heading_and_each_port_only_its_number() {
    // the kind, the labels; what stands at the ports, the headings
    type Case = (&'static str, &'static [&'static str], &'static [&'static str], &'static [&'static str]);
    let cases: [Case; 7] = [
        ("hdmi", &["HDMI out 1", "HDMI out 2", "HDMI out 3A", "HDMI out 4A"], &["1", "2", "3A", "4A"], &["HDMI out"]),
        ("hdmi", &["Input 1", "Input 2", "Input 5"], &["1", "2", "5"], &["Input (HDMI)"]),
        ("ethernet", &["LAN 1 (PoE out)", "LAN 2 (PoE out)", "LAN 8 (PoE out)"], &["1", "2", "8"], &["LAN (PoE out)"]),
        ("audio-analog", &["Line in 1-2", "Line in 3-4"], &["1-2", "3-4"], &["Line in (Audio)"]),
        ("hdmi", &["1", "2"], &["1", "2"], &["HDMI"]),
        ("other", &["1", "2"], &["1", "2"], &[]),
        ("hdmi", &["HDMI in 1"], &["HDMI in 1"], &[]),
    ];
    for (kind, labels, at_ports, headings) in cases {
        let s = row_of(kind, labels);
        let l = look(&s, None, &measure);
        assert_eq!(said_of(&l), (at_ports.to_vec(), headings.to_vec()), "{labels:?}");
        assert!(l.headings.iter().all(|h| h.port == "p0"), "{labels:?}");
    }
}

// spec: SHAPE-102
#[test]
fn shape_102_only_alike_neighbours_on_one_side_are_a_run() {
    let text = |ports: &[(&'static str, &'static str, &str, &'static str)]| {
        let l = look(&of(ports), None, &measure);
        let (at, headings) = said_of(&l);
        (at.join("|"), headings.join("|"))
    };
    let none = |ports: &[(&'static str, &'static str, &str, &'static str)]| assert_eq!(text(ports).1, "", "{ports:?}");
    let first = ("hdmi", "left", "In 1", "");
    for second in [
        ("sdi", "left", "In 2", ""),
        ("hdmi", "left", "In 2", "modes = [\"sdi\"]"),
        ("hdmi", "left", "In 2", "protocol = \"NAV\""),
        ("hdmi", "left", "Out 2", ""),
        ("hdmi", "left", "In 2 (loop)", ""),
        ("hdmi", "right", "In 2", ""),
        ("hdmi", "left", "In", ""),
    ] {
        none(&[first, second]);
    }
    // the direction: the helper writes "both", a set may say otherwise
    let mut ins = row_of("hdmi", &["In 1", "In 2"]);
    ins.ports[1].dir = super::model::Dir::In;
    assert!(look(&ins, None, &measure).headings.is_empty());
    // a number without a space before it is a part of the word
    none(&[("rs232", "left", "RS232", ""), ("rs232", "left", "RS232", "")]);
    let two = [("hdmi", "left", "In 1", ""), ("hdmi", "left", "In 2", ""), ("sdi", "left", "In 3", ""), ("sdi", "left", "In 4", ""), ("hdmi", "left", "In 5", "")];
    assert_eq!(text(&two), ("1|2|3|4|In 5 (HDMI)".into(), "In (HDMI)|In (SDI)".into()));
    // a port at a free position keeps its label and stands in no row, so it parts no run
    let free = [("hdmi", "top", "In 1", ""), ("hdmi", "top", "In 9", "at = [0.5, 0.7]"), ("hdmi", "top", "In 2", "")];
    assert_eq!(text(&free), ("1|In 9 (HDMI)|2".into(), "In (HDMI)".into()));
}

// spec: SHAPE-102
#[test]
fn shape_102_a_heading_is_centred_over_its_numbers_with_a_line_and_has_its_own_row_at_the_sides() {
    let long = "A heading much wider than all of its numbers";
    let labels = [format!("{long} 1"), format!("{long} 2")];
    for side in ["top", "bottom"] {
        let s = of(&labels.iter().map(|l| ("hdmi", side, l.as_str(), "")).collect::<Vec<_>>());
        let l = look(&s, None, &measure);
        let h = &l.headings[0];
        let [from, to] = h.line;
        assert!(from[1] == to[1] && to[0] - from[0] >= h.label.width, "the run is as wide as its heading: {h:?}");
        let middle = h.label.x + h.label.width / 2.0;
        assert!((middle - (from[0] + to[0]) / 2.0).abs() < 0.01 && (middle - (l.ports[0].x + l.ports[1].x) / 2.0).abs() < 0.01, "{h:?}");
        let numbers = &l.ports[0].label;
        // from the port inwards: its number, the line, the heading
        if side == "top" {
            assert!(numbers.y + numbers.height <= from[1] && from[1] <= h.label.y, "{numbers:?} {h:?}");
        } else {
            assert!(h.label.y + h.label.height <= from[1] && from[1] <= numbers.y, "{numbers:?} {h:?}");
        }
        assert_apart_and_inside(&l);
    }
    for side in ["left", "right"] {
        let s = of(&[("usb", side, "USB", ""), ("hdmi", side, "In 1", ""), ("hdmi", side, "In 2", ""), ("sdi", side, "SDI in 1", ""), ("sdi", side, "SDI in 2", "")]);
        let l = look(&s, None, &measure);
        let ys: Vec<f32> = l.ports.iter().map(|p| p.y).collect();
        assert_eq!(ys.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>(), [60.0, 24.0, 60.0, 24.0], "a row above each run, and half a row between two parts");
        for (h, first) in l.headings.iter().zip([1, 3]) {
            assert_eq!(h.label.y + h.label.height / 2.0, ys[first] - 24.0);
            assert_eq!(h.line, [[h.label.x, ys[first] - 12.0], [h.label.x + h.label.width, ys[first] - 12.0]], "under the heading, as wide as it");
        }
        assert!(l.ports[4].y < l.height);
        assert_apart_and_inside(&l);
    }
}

// spec: SHAPE-102, SHAPE-012
#[test]
fn shape_102_no_two_texts_overlap_in_any_shipped_shape() {
    let catalogue = shipped();
    let mut runs = 0;
    for s in catalogue.sets.iter().flat_map(|s| &s.families).flat_map(|f| &f.shapes) {
        let l = look(s, s.variants.first().map(|v| v.article.as_str()), &measure);
        assert_apart_and_inside(&l);
        assert_eq!(l.ports.iter().map(|p| &p.id).collect::<Vec<_>>(), s.ports.iter().map(|p| &p.id).collect::<Vec<_>>(), "{}", s.id);
        let header = l.article.as_ref().unwrap_or(&l.name);
        for h in &l.headings {
            let clear = h.label.y >= header.y + header.height + 6.0 || h.label.y + h.label.height + 6.0 <= l.name.y;
            assert!(clear, "{}: {h:?} is close to the name or article number", s.id);
        }
        for [from, to] in l.headings.iter().map(|h| h.line) {
            let dot = l.ports.iter().find(|p| (p.y - from[1]).abs() < PORT_SIZE / 2.0 && p.x + PORT_SIZE / 2.0 > from[0] && p.x - PORT_SIZE / 2.0 < to[0]);
            assert_eq!(dot, None, "{}: a line through a dot", s.id);
            assert!(from[0] >= 0.0 && to[0] <= l.width && from[1] > 0.0 && from[1] < l.height, "{}", s.id);
            let crossed = labels(&l).into_iter().find(|a| a.y < from[1] && from[1] < a.y + a.height && a.x < to[0] && from[0] < a.x + a.width);
            assert_eq!(crossed, None, "{}: a line through a text", s.id);
        }
        runs += l.headings.len();
    }
    assert!(runs > 20, "the shipped shapes have runs: {runs}");
}

// spec: SHAPE-102
#[test]
fn shape_102_a_run_stands_half_a_row_apart_from_what_is_above_and_below_it() {
    let port = |side: &'static str, label: &'static str| ("hdmi", side, label, "");
    // without top ports and article number the rows start below the name
    let rows_start = 16.0 + 25.0 + 8.0;
    let cases: [(&[&'static str], &[f32]); 4] = [
        // nothing above and nothing after: no room
        (&["In 1", "In 2"], &[36.0, 60.0]),
        // a single port after a run stands apart from it
        (&["In 1", "In 2", "Aux"], &[36.0, 60.0, 96.0]),
        (&["Aux", "In 1", "In 2"], &[12.0, 72.0, 96.0]),
        // a run after a run: half a row, not two halves
        (&["In 1", "In 2", "Out 1", "Out 2"], &[36.0, 60.0, 120.0, 144.0]),
    ];
    for (labels, below) in cases {
        for side in ["left", "right"] {
            let l = look(&of(&labels.iter().map(|label| port(side, label)).collect::<Vec<_>>()), None, &measure);
            assert_eq!(l.ports.iter().map(|p| p.y - rows_start).collect::<Vec<_>>(), below, "{side} {labels:?}");
            // no room at the end, but what the picture needs below (SHAPE-110)
            let rows_end = rows_start + below[below.len() - 1] + 12.0 + 16.0;
            assert!(l.height == rows_end || l.height == (rows_end + 84.0 * 0.7 + 16.0).ceil(), "{}", l.height);
            assert_apart_and_inside(&l);
        }
    }
    // both at once, and the other side counts its own rows
    let l = look(&of(&[port("left", "Aux"), port("left", "In 1"), port("left", "In 2"), port("left", "USB"), port("right", "One"), port("right", "Two"), port("right", "Three")]), None, &measure);
    assert_eq!(l.ports.iter().map(|p| p.y - rows_start).collect::<Vec<_>>(), [12.0, 72.0, 96.0, 132.0, 12.0, 36.0, 60.0]);
    assert_apart_and_inside(&l);
}

/// Whether the picture of `look` keeps eight points to the outline, the mark, every dot, text and line.
fn assert_picture_is_free(look: &Look, way: Way, what: &str) {
    let [x, y, w] = look.picture.unwrap_or_else(|| panic!("{what}: no picture"));
    let (right, bottom) = (x + w, y + w * 0.7);
    assert!((84.0..=260.0).contains(&w) && x >= 8.0 && y >= 8.0 && right <= look.width - 8.0 + 0.01 && bottom <= look.height - 8.0 + 0.01, "{what}: {x} {y} {w}");
    let meets = |l: f32, t: f32, r: f32, b: f32| x < r + 7.99 && l - 7.99 < right && y < b + 7.99 && t - 7.99 < bottom;
    for l in labels(look) {
        assert!(!meets(l.x, l.y, l.x + l.width, l.y + l.height), "{what}: the picture meets {}", l.text);
    }
    let half = PORT_SIZE / 2.0;
    assert!(!look.ports.iter().any(|p| meets(p.x - half, p.y - half, p.x + half, p.y + half)), "{what}: the picture meets a port");
    assert!(!look.headings.iter().any(|h| meets(h.line[0][0], h.line[0][1], h.line[1][0], h.line[1][1])), "{what}: the picture meets a line");
    assert!(way == Way::Both || !meets(0.0, 0.0, MARK_REACH, MARK_REACH), "{what}: the picture meets the mark");
}

// spec: SHAPE-110
#[test]
fn shape_110_every_shipped_shape_has_its_picture_free_of_ports_texts_and_lines_and_its_name_clear() {
    let catalogue = shipped();
    let (mut without, mut grew) = (Vec::new(), Vec::new());
    for s in catalogue.sets.iter().flat_map(|s| &s.families).flat_map(|f| &f.shapes) {
        let article = s.variants.first().map(|v| v.article.as_str());
        let (plain, l) = (look_before_room(s, article, &measure), look(s, article, &measure));
        if (l.width, l.height) != (plain.width, plain.height) {
            grew.push(format!("{}: {} x {} to {} x {}", s.id, plain.width, plain.height, l.width, l.height));
        }
        if l.picture.is_none() {
            without.push(s.id.clone());
            continue;
        }
        assert_picture_is_free(&l, s.way, &s.id);
        let dots = l.ports.iter().any(|p| l.name.x < p.x + PORT_SIZE / 2.0 && p.x - PORT_SIZE / 2.0 < l.name.x + l.name.width && l.name.y < p.y + PORT_SIZE / 2.0 && p.y - PORT_SIZE / 2.0 < l.name.y + l.name.height);
        assert!(!dots && l.name.x >= MARK_REACH && l.name.y >= MARK_REACH, "{}: the name meets a port or the mark", s.id);
    }
    assert!(without.is_empty(), "without a picture:\n{}\ngrown for their picture:\n{}", without.join("\n"), grew.join("\n"));
}

// spec: SHAPE-110
#[test]
fn shape_110_a_box_without_room_grows_on_a_side_without_ports() {
    let port = |side: &'static str| ("hdmi", side, "A long port label here", "");
    let sides = look(&of(&[port("left"), port("right")]), None, &measure);
    let ends = look(&of(&[port("top"), port("bottom")]), None, &measure);
    for l in [&sides, &ends] {
        assert_picture_is_free(l, Way::Both, "grown");
        assert_apart_and_inside(l);
    }
    // the ports of the sides keep their rows, those of the ends their edges
    assert!(sides.ports[0].y == sides.ports[1].y && sides.ports[1].x == sides.width);
    assert!(ends.ports[0].y == 0.0 && ends.ports[1].y == ends.height);
}
