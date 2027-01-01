//! Where the end of a cable goes (DRAW-037), on made-up boards.

use super::board::{Area, Builder, Handle, NewPort, NewSlot, Owner, Page};
use super::board_file::Point;
use super::label::{DeviceLabel, PortLabel, SlotLabel};
use super::snap::{aim, port_side, targets, Aim, Edges};
use super::{Cables, Dir};

fn handle(name: &str) -> Handle {
    Handle::new(name.into())
}

fn edges(left: f32, top: f32, right: f32, bottom: f32) -> Edges {
    Edges { left, top, right, bottom }
}

fn at(x: f32, y: f32) -> Point {
    Point { x, y }
}

/// Two devices, `one` with two ports of one id and a slot, `two` with one port.
fn page() -> Page {
    let area = Area { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
    let device = DeviceLabel { device: "demo/box/a".into(), article: None, set: "1".into(), origin: None, maker: None, maker_url: None, details: None, object: None };
    let port = PortLabel { slot: None, port: "in".into(), label: None, kinds: vec!["hdmi".into()], dir: Dir::In, cables: Cables::One, protocol: None, object: None };
    let slot = SlotLabel { slot: "s".into(), takes: "card".into(), board: None };
    let mut builder = Builder::default();
    let page = builder.page(handle(""), None);
    let one = builder.device(page, handle("one"), area, &device).unwrap();
    let two = builder.device(page, handle("two"), area, &device).unwrap();
    for (owner, name) in [(one, "one-in"), (one, "one-copy"), (two, "two-in")] {
        builder.port(page, Owner::One(owner), NewPort { handle: handle(name), area, label: &port });
    }
    builder.slot(page, Owner::One(one), NewSlot { handle: handle("cell"), area, label: &slot });
    builder.finish().0.pages.remove(0)
}

// spec: DRAW-037, SHAPE-100
#[test]
fn draw_037_the_targets_are_every_port_with_its_body_and_the_slot_cells_of_the_shown_devices() {
    let page = page();
    let body = edges(0.0, 0.0, 200.0, 100.0);
    let both = targets(&page, |number, _| Some(edges(number as f32, 0.0, 200.0, 100.0)));
    let names: Vec<(&str, f32)> = both.ports.iter().map(|p| (p.0.raw(), p.1.left)).collect();
    assert_eq!(names, [("one-in", 0.0), ("one-copy", 0.0), ("two-in", 1.0)]);
    assert_eq!(both.barred, [&handle("cell")]);
    // a device whose body is not shown: neither its ports nor its cells
    let second = targets(&page, |_, device| (device.handle == handle("two")).then_some(body));
    assert_eq!(second.ports, [(&handle("two-in"), body)]);
    assert!(second.barred.is_empty());
}

// spec: DRAW-037, SHAPE-100
#[test]
fn draw_037_an_end_takes_the_nearest_port_and_never_the_body_under_the_other_end() {
    let port = |name: &'static str, x: f32, other: bool| (name, edges(x, 0.0, x + 10.0, 10.0), other);
    let two = [port("a", 0.0, false), port("b", 20.0, false)];
    assert_eq!(aim(at(18.0, 5.0), 10.0, two.into_iter()), Aim::Port("b"));
    // as near to both middles: the first
    assert_eq!(aim(at(15.0, 5.0), 10.0, two.into_iter()), Aim::Port("a"));
    // beyond the reach of both
    assert_eq!(aim(at(50.0, 5.0), 10.0, two.into_iter()), Aim::Others);
    // only the port of the other end is near
    assert_eq!(aim(at(5.0, 5.0), 3.0, [port("a", 0.0, true), port("b", 100.0, false)].into_iter()), Aim::<&str>::Nothing);
    // another port is near too, though farther: it is taken
    assert_eq!(aim(at(5.0, 5.0), 20.0, [port("a", 0.0, true), port("b", 20.0, false)].into_iter()), Aim::Port("b"));
    // a box turned inside out is nowhere
    assert_eq!(aim(at(5.0, 5.0), 10.0, [("c", edges(10.0, 0.0, 0.0, 10.0), false)].into_iter()), Aim::Others);
}

// spec: DRAW-037, SHAPE-100
#[test]
fn draw_037_the_end_on_a_port_sits_on_the_side_of_the_body_the_port_is_nearest_to() {
    let body = edges(0.0, 0.0, 100.0, 100.0);
    for (port, side) in [(at(50.0, 4.0), [0.5, 0.0]), (at(96.0, 50.0), [1.0, 0.5]), (at(50.0, 96.0), [0.5, 1.0]), (at(4.0, 50.0), [0.0, 0.5])] {
        assert_eq!(port_side(port, body), side, "{port:?}");
    }
    // equally near: top, right, bottom, left
    assert_eq!(port_side(at(50.0, 50.0), body), [0.5, 0.0]);
    assert_eq!(port_side(at(90.0, 90.0), body), [1.0, 0.5]);
    assert_eq!(port_side(at(10.0, 90.0), body), [0.5, 1.0]);
}
