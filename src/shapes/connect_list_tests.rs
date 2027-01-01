use super::*;
use crate::shapes::board::{Area, BoardPort, Cable, Device, End, Handle, Page, PortId, ShapeRef};
use crate::shapes::{Cables, Dir};

fn area(x: f32, y: f32) -> Area {
    Area { x, y, w: 100.0, h: 60.0 }
}

fn port(id: &str, kind: &str, dir: Dir, protocol: Option<&str>) -> BoardPort {
    BoardPort {
        handle: Handle::new(id.to_string()),
        area: area(0.0, 0.0),
        id: PortId { slot: None, port: id.to_string() },
        label: None,
        kinds: vec![kind.to_string()],
        dir,
        cables: Cables::One,
        protocol: protocol.map(str::to_string),
        counts: true,
        object: None,
    }
}

fn device(name: &str, x: f32, y: f32, ports: Vec<BoardPort>) -> Device {
    let shape = ShapeRef { shape: "set/box".to_string(), article: None, set: "1".to_string(), origin: None };
    Device { handle: Handle::new(name.to_string()), area: area(x, y), shape, name: Some(name.to_string()), ports, slots: Vec::new(), link: None }
}

/// The source with one HDMI output, then a device right of it and one below it, with a used input on the first.
fn page() -> Page {
    let source = device("source", 0.0, 0.0, vec![port("out", "hdmi", Dir::Out, None)]);
    let below = device("below", 0.0, 500.0, vec![port("in", "hdmi", Dir::In, None), port("dvi", "dvi", Dir::In, None), port("out2", "hdmi", Dir::Out, None), port("usb", "usb", Dir::In, None), port("odd", "other", Dir::In, None)]);
    let right = device("right", 300.0, 0.0, vec![port("taken", "hdmi", Dir::In, None), port("free", "hdmi", Dir::In, None)]);
    let cable = Cable { handle: Handle::new("c".to_string()), from: End::Port { device: 2, port: 0 }, to: End::Free };
    Page { handle: Handle::new(String::new()), name: None, devices: vec![source, below, right], cables: vec![cable], loose: Vec::new(), shapes: Vec::new() }
}

/// What a goal is, as words.
fn said(page: &Page, goal: Goal) -> String {
    match goal {
        Goal::Port(at) => format!("{}.{}", device_name(&page.devices[at.device]), port_name(&page.devices[at.device].ports[at.port])),
        Goal::Device(n) => device_name(&page.devices[n]),
        Goal::Plain(n) => format!("plain{n}"),
    }
}

#[test]
fn draw_071_the_ports_of_a_device_stand_free_first_in_their_own_order() {
    let page = page();
    assert_eq!(ports_of(&page, 2), vec![(1, false), (0, true)]);
    assert_eq!(ports_of(&page, 1), vec![(0, false), (1, false), (2, false), (3, false), (4, false)]);
    assert!(ports_of(&page, 9).is_empty());
}

#[test]
fn draw_071_fitting_and_free_first_then_used_then_what_is_not_known_then_what_does_not_fit() {
    let page = page();
    let from = At { device: 0, port: 0 };
    let ranked = goals(&page, Some(from), Some(Goal::Port(from)), &[]);
    let names: Vec<String> = ranked.iter().map(|r| said(&page, r.goal)).collect();
    // right (higher up) stands before below; the adapter after the direct fits
    assert_eq!(names, ["right.free", "below.in", "below.dvi", "right.taken", "below.odd", "below.out2", "below.usb"]);
    let verdicts: Vec<&Verdict> = ranked.iter().map(|r| &r.verdict).collect();
    assert_eq!(verdicts[2], &Verdict::Fits(Fit::Adapter));
    assert!(ranked[3].used);
    assert_eq!(verdicts[4], &Verdict::Unknown);
    assert_eq!(verdicts[5], &Verdict::Not(Why::Direction));
    assert_eq!(verdicts[6], &Verdict::Not(Why::Kind));
}

#[test]
fn draw_071_two_protocols_on_a_network_say_so() {
    let dante = port("a", "ethernet", Dir::Both, Some("Dante"));
    let nav = port("b", "ethernet", Dir::Both, Some("NAV"));
    let page = Page { handle: Handle::new(String::new()), name: None, devices: vec![device("a", 0.0, 0.0, vec![dante]), device("b", 300.0, 0.0, vec![nav])], cables: Vec::new(), loose: Vec::new(), shapes: Vec::new() };
    let from = At { device: 0, port: 0 };
    let ranked = goals(&page, Some(from), Some(Goal::Port(from)), &[]);
    assert_eq!(ranked.iter().map(|r| r.verdict.clone()).collect::<Vec<_>>(), [Verdict::Not(Why::Protocol)]);
}

#[test]
fn draw_071_without_a_port_to_start_at_nothing_is_judged() {
    let mut page = page();
    page.devices.push(device("bare", 600.0, 0.0, Vec::new()));
    let ranked = goals(&page, None, Some(Goal::Device(3)), &[area(0.0, 900.0)]);
    assert!(ranked.iter().all(|r| r.verdict == Verdict::Unknown));
    assert_eq!(ranked.iter().map(|r| r.used).filter(|&u| u).count(), 1);
    assert!(ranked.last().is_some_and(|r| r.used), "the used port stands after the free ones");
    assert!(!ranked.iter().any(|r| r.goal == Goal::Device(3)));
    assert!(ranked.iter().any(|r| r.goal == Goal::Plain(0)));
    let with = goals(&page, None, None, &[]);
    assert!(with.iter().any(|r| r.goal == Goal::Device(3)), "a device without ports is a goal");
}

#[test]
fn draw_071_names_that_are_alike_are_numbered_in_reading_order() {
    let rows = [("Amp", area(300.0, 0.0)), ("Screen", area(0.0, 0.0)), ("Amp", area(0.0, 0.0)), ("Amp", area(0.0, 500.0))];
    assert_eq!(tell_apart(&rows), [Some((2, 3)), None, Some((1, 3)), Some((3, 3))]);
}
