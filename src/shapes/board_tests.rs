//! The builder of a board against boards written by hand (SHAPE-097, SHAPE-101): every format uses it, so no test of a format would
//! see its mistakes. And the labels as fields, without a format (SHAPE-098).

use super::board::*;
use super::label::*;
use super::{Cables, Dir, Origin};
use crate::device_details::{DetailsId, ObjectUrl};
use crate::limits::{MAX_SHAPE_LABEL, MAX_SHAPE_PORT_LIST};

fn h(raw: &str) -> Handle {
    Handle::new(raw.into())
}

/// A box told apart by its left edge.
fn at(x: f32) -> Area {
    Area { x, y: 2.0, w: 3.0, h: 4.0 }
}

fn device_label(shape: &str, article: Option<&str>, origin: Option<&str>) -> DeviceLabel {
    DeviceLabel { device: shape.into(), article: article.map(String::from), set: "7".into(), origin: origin.map(String::from), maker: None, maker_url: None, details: None, object: None }
}

fn port_label(port: &str, slot: Option<&str>) -> PortLabel {
    PortLabel { port: port.into(), label: None, kinds: vec!["dtp".into(), "xtp".into()], dir: Dir::Out, cables: Cables::Several, protocol: Some("NAV".into()), slot: slot.map(String::from), object: None }
}

fn put_port(b: &mut Builder, page: PageAt, owner: Owner, handle: &str, x: f32, label: &PortLabel) {
    b.port(page, owner, NewPort { handle: h(handle), area: at(x), label });
}

/// The port [`port_label`] makes, written out.
fn port(handle: &str, x: f32, slot: Option<&str>, port: &str, label: Option<&str>, counts: bool) -> BoardPort {
    BoardPort {
        handle: h(handle),
        area: at(x),
        id: PortId { slot: slot.map(String::from), port: port.into() },
        label: label.map(String::from),
        kinds: vec!["dtp".into(), "xtp".into()],
        dir: Dir::Out,
        cables: Cables::Several,
        protocol: Some("NAV".into()),
        counts,
        object: None,
    }
}

fn end(device: usize, port: usize) -> End {
    End::Port { device, port }
}

fn cable(handle: &str, from: End, to: End) -> Cable {
    Cable { handle: h(handle), from, to }
}

fn loose(handle: &str, why: Why) -> Loose {
    Loose { handle: h(handle), why }
}

/// Two pages with devices and an empty one, with everything a format can bring: what is said twice, twice claimed or without a
/// device.
fn built() -> Board {
    let mut b = Builder::default();
    let first = b.page(h("p0"), None);
    let second = b.page(h("p1"), Some("Second".into()));
    b.page(h("p2"), Some("Empty".into()));
    assert!(b.item(&h("foreign")));
    assert!(!b.item(&h("foreign")));

    let a = b.device(first, h("a"), at(1.0), &device_label("demo/a", None, Some("vault"))).unwrap();
    let c = b.device(second, h("c"), at(30.0), &device_label("demo/c", None, None)).unwrap();
    b.loose_body(first, h("grouped"), Why::TwoDevices, &device_label("demo/grouped", None, None));
    b.loose_body(first, h("a"), Why::Alone, &device_label("demo/taken", None, None));
    let d = b.device(first, h("b"), at(2.0), &device_label("demo/b", Some("B-1"), Some("demo-addon"))).unwrap();
    assert!(b.device(first, h("a"), at(99.0), &device_label("demo/again", None, None)).is_none(), "a device twice under one handle");
    assert_eq!((a.index(), c.index(), d.index()), (0, 0, 1));

    put_port(&mut b, first, Owner::One(a), "a1", 3.0, &port_label("out", None));
    put_port(&mut b, first, Owner::One(a), "a2", 4.0, &port_label("out", None));
    put_port(&mut b, first, Owner::One(a), "a3", 5.0, &port_label("hdmi", Some("in1")));
    put_port(&mut b, first, Owner::One(a), "a4", 6.0, &port_label("hdmi", Some("in2")));
    put_port(&mut b, first, Owner::One(d), "b1", 7.0, &port_label("out", None));
    put_port(&mut b, first, Owner::One(d), "a1", 8.0, &port_label("late", None));
    put_port(&mut b, first, Owner::Two, "two", 9.0, &port_label("out", None));
    put_port(&mut b, first, Owner::None, "lone", 10.0, &port_label("out", None));
    put_port(&mut b, second, Owner::One(c), "c1", 31.0, &port_label("out", None));

    let empty = SlotLabel { slot: "in1".into(), takes: "xtp-board".into(), board: None };
    let fitted = SlotLabel { board: Some(BoardLabel { board: "demo/board".into(), article: None, set: "2".into(), origin: Some("vault".into()) }), ..empty.clone() };
    b.slot(first, Owner::One(a), NewSlot { handle: h("cell"), area: at(11.0), label: &fitted });
    b.slot(first, Owner::One(a), NewSlot { handle: h("cell-copy"), area: at(12.0), label: &empty });
    b.slot(first, Owner::None, NewSlot { handle: h("lone-cell"), area: at(13.0), label: &empty });
    b.loose(first, h("bare"), Why::Alone);
    b.loose(first, h("bare"), Why::NoDevice);

    b.name(a, "  ");
    b.name(a, " Rack\n1 ");
    b.name(a, "Second");
    b.port_text(a, None, "out".into(), "Output");
    b.port_text(a, None, "out".into(), "Later");
    b.port_text(a, Some("in2".into()), "hdmi".into(), "In 2");

    let cables: [(&str, Option<&str>, Option<&str>); 9] = [
        ("k0", Some("a1"), Some("b1")),
        ("k1", Some("a2"), Some("b")),
        ("k2", Some("a1"), Some("foreign")),
        ("k3", Some("gone"), Some("a1")),
        ("k4", None, Some("a1")),
        ("k5", Some("a1"), Some("a1")),
        ("body to foreign", Some("b"), Some("foreign")),
        ("k6", Some("a1"), Some("c1")),
        ("k7", Some("two"), Some("a3")),
    ];
    for (name, from, to) in cables {
        b.cable(first, h(name), from.map(h), to.map(h));
    }
    let (board, steps) = b.finish();
    assert_eq!(steps, 9, "one look for each connection");
    board
}

// spec: SHAPE-097, SHAPE-101
#[test]
fn shape_097_the_builder_makes_the_board_that_was_written_out_by_hand() {
    let shape = |shape: &str, article: Option<&str>, set: &str, origin| ShapeRef { shape: shape.into(), article: article.map(String::from), set: set.into(), origin };
    let fitted = shape("demo/board", None, "2", Some(Origin::Vault));
    let a = Device {
        handle: h("a"),
        area: at(1.0),
        shape: shape("demo/a", None, "7", Some(Origin::Vault)),
        name: Some("Rack 1".into()),
        ports: vec![port("a1", 3.0, None, "out", Some("Output"), true), port("a2", 4.0, None, "out", Some("Output"), false), port("a3", 5.0, Some("in1"), "hdmi", None, true), port("a4", 6.0, Some("in2"), "hdmi", Some("In 2"), true)],
        slots: vec![
            BoardSlot { handle: h("cell"), area: at(11.0), slot: "in1".into(), takes: "xtp-board".into(), board: Some(fitted), counts: true },
            BoardSlot { handle: h("cell-copy"), area: at(12.0), slot: "in1".into(), takes: "xtp-board".into(), board: None, counts: false },
        ],
        link: None,
    };
    let b = Device { handle: h("b"), area: at(2.0), shape: shape("demo/b", Some("B-1"), "7", Some(Origin::Addon("demo-addon".into()))), name: None, ports: vec![port("b1", 7.0, None, "out", None, true)], slots: vec![], link: None };
    let c = Device { handle: h("c"), area: at(30.0), shape: shape("demo/c", None, "7", None), name: None, ports: vec![port("c1", 31.0, None, "out", None, true)], slots: vec![], link: None };
    let first = Page {
        handle: h("p0"),
        name: None,
        devices: vec![a, b],
        cables: vec![
            cable("k0", end(0, 0), end(1, 0)),
            cable("k1", end(0, 1), End::Other(h("b"))),
            cable("k2", end(0, 0), End::Other(h("foreign"))),
            cable("k3", End::Free, end(0, 0)),
            cable("k4", End::Free, end(0, 0)),
            cable("k5", end(0, 0), end(0, 0)),
            cable("k6", end(0, 0), End::Other(h("c1"))),
            cable("k7", End::Other(h("two")), end(0, 2)),
        ],
        shapes: vec![shape("demo/a", None, "7", Some(Origin::Vault)), shape("demo/grouped", None, "7", None), shape("demo/b", Some("B-1"), "7", Some(Origin::Addon("demo-addon".into())))],
        loose: vec![loose("grouped", Why::TwoDevices), loose("two", Why::TwoDevices), loose("lone", Why::NoDevice), loose("lone-cell", Why::NoDevice), loose("bare", Why::Alone)],
    };
    let second = Page { handle: h("p1"), name: Some("Second".into()), devices: vec![c], cables: vec![], loose: vec![], shapes: vec![shape("demo/c", None, "7", None)] };
    let third = Page { handle: h("p2"), name: Some("Empty".into()), devices: vec![], cables: vec![], loose: vec![], shapes: vec![] };
    assert_eq!(built(), Board { stamp: 0, pages: vec![first, second, third] });
}

// spec: SHAPE-097
#[test]
fn shape_097_a_text_a_person_sees_is_cut_at_its_limit() {
    for (length, kept) in [(MAX_SHAPE_LABEL, MAX_SHAPE_LABEL), (MAX_SHAPE_LABEL + 1, MAX_SHAPE_LABEL)] {
        let text = "ä".repeat(length);
        let mut b = Builder::default();
        let page = b.page(h("p"), Some(text.clone()));
        let a = b.device(page, h("a"), at(0.0), &device_label("demo/a", None, None)).unwrap();
        put_port(&mut b, page, Owner::One(a), "a1", 0.0, &port_label("out", None));
        b.name(a, &text);
        b.port_text(a, None, "out".into(), &text);
        let (board, _) = b.finish();
        let page = &board.pages[0];
        for seen in [&page.name, &page.devices[0].name, &page.devices[0].ports[0].label] {
            assert_eq!(seen.as_deref().map(|s| s.chars().count()), Some(kept), "{length}");
        }
    }
}

// spec: SHAPE-097
#[test]
fn shape_097_a_handle_has_no_way_to_be_written_out() {
    let source = include_str!("board.rs").replace("\r\n", "\n");
    let before = source.split("pub struct Handle").next().unwrap();
    let derives = before.rsplit("#[derive(").next().unwrap();
    assert!(derives.starts_with("Clone, Debug, PartialEq, Eq, Hash)]"), "{derives}");
    for way in ["Display for Handle", "Serialize for Handle", "From<Handle>", "Deref for Handle"] {
        assert!(!source.contains(way), "{way}");
    }
}

// spec: SHAPE-103, SHAPE-097
#[test]
fn shape_103_the_builder_gives_a_port_its_name() {
    let long = "a".repeat(MAX_SHAPE_LABEL);
    let said = format!("{long} (DTP/XTP)");
    // the full name in the label, the text at the port, the name in the model
    let cases = [
        (Some("HDMI out 3"), Some("3"), Some("HDMI out 3")),
        (Some("HDMI out 3"), None, Some("HDMI out 3")),
        (Some("HDMI out 3"), Some("Camera"), Some("Camera")),
        // Shale's own text is told before it is cut
        (Some(long.as_str()), Some(said.as_str()), Some(long.as_str())),
        (None, Some("3"), Some("3")),
        (None, None, None),
    ];
    for (full, at_port, name) in cases {
        let mut b = Builder::default();
        let page = b.page(h("p"), None);
        let a = b.device(page, h("a"), at(0.0), &device_label("demo/a", None, None)).unwrap();
        put_port(&mut b, page, Owner::One(a), "a1", 0.0, &PortLabel { label: full.map(String::from), ..port_label("out", None) });
        if let Some(text) = at_port {
            b.port_text(a, None, "out".into(), text);
        }
        let (board, _) = b.finish();
        assert_eq!(board.pages[0].devices[0].ports[0].label.as_deref(), name, "{full:?} {at_port:?}");
    }
}

/// Fields as a format would keep them, without a format.
struct Kept(Vec<(&'static str, Field)>);

impl Fields for Kept {
    fn has(&self, key: &str) -> bool {
        self.0.iter().any(|(k, _)| *k == key)
    }

    fn text(&self, key: &str) -> Option<&str> {
        self.0.iter().find(|(k, _)| *k == key).and_then(|(_, v)| match v {
            Field::Text(text) => Some(text.as_str()),
            Field::List(_) => None,
        })
    }

    fn list(&self, key: &str, max: usize) -> Option<Vec<&str>> {
        match self.0.iter().find(|(k, _)| *k == key) {
            Some((_, Field::List(texts))) if texts.len() <= max => Some(texts.iter().map(String::as_str).collect()),
            _ => None,
        }
    }
}

// spec: SHAPE-098, SHAPE-050, SHAPE-065
#[test]
fn shape_098_every_label_comes_back_from_its_fields() {
    let fitted = BoardLabel { board: "demo/board".into(), article: Some("B-1".into()), set: "2".into(), origin: Some("vault".into()) };
    let empty = SlotLabel { slot: "in1".into(), takes: "xtp-board".into(), board: None };
    let labels = [
        Label::Device(device_label("demo/a", Some("A-1"), Some("demo-addon"))),
        Label::Device(device_label("demo/a", None, None)),
        Label::Port(port_label("out", Some("in1"))),
        Label::Port(PortLabel { label: Some("HDMI out 1".into()), ..port_label("out", None) }),
        Label::Text(TextLabel::Run { port: "out".into(), slot: Some("in1".into()) }),
        Label::Text(TextLabel::Name),
        Label::Text(TextLabel::Article),
        Label::Text(TextLabel::Port { port: "out".into(), slot: Some("in1".into()) }),
        Label::Text(TextLabel::Slot("in1".into())),
        Label::Slot(empty.clone()),
        Label::Slot(SlotLabel { board: Some(fitted), ..empty }),
    ];
    for label in labels {
        let fields = label.fields();
        assert!(fields.iter().all(|(key, _)| KEYS.contains(key)), "{label:?}");
        assert_eq!(Label::from_fields(&Kept(fields)), Some(label));
    }
}

// spec: SHAPE-098, SHAPE-052
#[test]
fn shape_098_the_limits_of_a_label_hold_at_their_last_character() {
    let text = |n: usize| Field::Text("a".repeat(n));
    let body = |device: usize, article: usize| Kept(vec![("device", text(device)), ("article", text(article)), ("set", text(1))]);
    assert!(Label::from_fields(&body(320, MAX_SHAPE_LABEL)).is_some());
    assert!(Label::from_fields(&body(321, MAX_SHAPE_LABEL)).is_none());
    assert!(Label::from_fields(&body(320, MAX_SHAPE_LABEL + 1)).is_none());
    let port = |id: usize, kinds: usize| Kept(vec![("port", text(id)), ("kinds", Field::List(vec!["hdmi".into(); kinds])), ("dir", Field::Text("in".into())), ("cables", Field::Text("one".into()))]);
    assert!(Label::from_fields(&port(100, MAX_SHAPE_PORT_LIST + 1)).is_some());
    assert!(Label::from_fields(&port(101, 1)).is_none());
    assert!(Label::from_fields(&port(1, MAX_SHAPE_PORT_LIST + 2)).is_none());
    assert!(Label::from_fields(&port(1, 0)).is_none());
}

struct Keys(Vec<(&'static str, Field)>);

impl Fields for Keys {
    fn has(&self, key: &str) -> bool {
        self.0.iter().any(|f| f.0 == key)
    }

    fn text(&self, key: &str) -> Option<&str> {
        self.0.iter().find_map(|f| match &f.1 {
            Field::Text(t) if f.0 == key => Some(t.as_str()),
            _ => None,
        })
    }

    fn list(&self, key: &str, max: usize) -> Option<Vec<&str>> {
        self.0.iter().find_map(|f| match &f.1 {
            Field::List(l) if f.0 == key && l.len() <= max => Some(l.iter().map(String::as_str).collect()),
            _ => None,
        })
    }
}

// spec: SHAPE-052, SHAPE-065, SHAPE-083
#[test]
fn shape_065_the_link_keys_come_back_and_a_broken_one_costs_only_itself() {
    let id = DetailsId::parse("00112233445566778899aabbccddeeff");
    let url = ObjectUrl::parse("https://inventory.example/dcim/devices/17/");
    let device = DeviceLabel { details: id, object: url.clone(), ..device_label("demo/a", None, None) };
    let port = PortLabel { object: url.clone(), ..port_label("out", None) };
    for label in [Label::Device(device.clone()), Label::Port(port.clone())] {
        assert_eq!(Label::from_fields(&Keys(label.fields())), Some(label));
    }
    for (key, value) in [("details", "nope"), ("details", "00112233445566778899AABBCCDDEEFF"), ("object", "file:///etc/passwd"), ("object", "")] {
        let mut fields = Label::Device(device.clone()).fields();
        fields.iter_mut().filter(|f| f.0 == key).for_each(|f| f.1 = Field::Text(value.into()));
        let expected = DeviceLabel { details: id.filter(|_| key != "details"), object: url.clone().filter(|_| key != "object"), ..device.clone() };
        assert_eq!(Label::from_fields(&Keys(fields)), Some(Label::Device(expected)), "{key} {value}");
    }
    let mut fields = Label::Port(port.clone()).fields();
    fields.iter_mut().filter(|f| f.0 == "object").for_each(|f| f.1 = Field::List(vec![]));
    assert_eq!(Label::from_fields(&Keys(fields)), Some(Label::Port(PortLabel { object: None, ..port })));
    assert!(!KEYS.contains(&"details") && !KEYS.contains(&"object"), "writing a label must never remove the link");
}

// spec: SHAPE-083
#[test]
fn shape_083_the_object_is_the_home_when_a_label_has_both_links() {
    let id = DetailsId::parse("00112233445566778899aabbccddeeff").unwrap();
    let url = ObjectUrl::parse("https://inventory.example/dcim/devices/17/").unwrap();
    let mut b = Builder::default();
    let page = b.page(h("p"), None);
    for (handle, details, object) in [("a", Some(id), None), ("b", Some(id), Some(url.clone())), ("c", None, None)] {
        let label = DeviceLabel { details, object, ..device_label("demo/a", None, None) };
        let at_device = b.device(page, h(handle), at(0.0), &label).unwrap();
        put_port(&mut b, page, Owner::One(at_device), &format!("{handle}1"), 1.0, &PortLabel { object: label.object.clone(), ..port_label("out", None) });
    }
    let board = b.finish().0;
    let links: Vec<_> = board.pages[0].devices.iter().map(|d| (d.link.clone(), d.ports[0].object.clone())).collect();
    assert_eq!(links, [(Some(Link::Details(id)), None), (Some(Link::Object(url.clone())), Some(url)), (None, None)]);
}
