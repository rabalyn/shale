//! One hue per kind of wiring in an open drawing (DRAW-056): the shades of the cables, the legend, the three ways to choose, the table
//! of base colours, and that nothing of the file changes.

use super::super::follow::tests::{add, arrow, binding, device, label, open, Built};
use super::super::ui_tests::H;
use super::super::*;
use crate::draw_editor::{Document, LineColouring};
use crate::shapes::label::{Label, PortLabel};
use crate::shapes::{cable_palette, hue_places, Cables, Dir, HueGroup, HUE_DEFAULTS};

/// A device whose two ports are of `kind`.
fn of_kind(d: &mut DrawingDoc, x: f32, group: &str, kind: &str) -> Built {
    let built = device(d, (x, 0.0), group);
    for (n, port) in built.ports.iter().enumerate() {
        let port_label = PortLabel { port: format!("p{n}"), label: None, kinds: vec![kind.into()], dir: Dir::Both, cables: Cables::One, protocol: None, slot: None, object: None };
        label(d, port, group, Label::Port(port_label));
    }
    d.changed();
    built
}

fn cable(d: &mut DrawingDoc, from: &Built, to: &Built, y: f32) -> String {
    arrow(d, &[(206.0, y), (394.0, y)], binding(0, &from.ports[1], [1.0, 0.5]), binding(0, &to.ports[0], [0.0, 0.5]))
}

/// An HDMI cable and a USB cable, coloured by kind.
pub(crate) fn two_kinds() -> (DrawingDoc, String, String) {
    let mut d = open("a.excalidraw", "");
    let (a, b) = (of_kind(&mut d, 0.0, "g1", "hdmi"), of_kind(&mut d, 400.0, "g2", "hdmi"));
    let (c, e) = (of_kind(&mut d, 800.0, "g3", "usb"), of_kind(&mut d, 1200.0, "g4", "usb"));
    let hdmi = cable(&mut d, &a, &b, 50.0);
    let usb = arrow(&mut d, &[(1006.0, 50.0), (1194.0, 50.0)], binding(0, &c.ports[1], [1.0, 0.5]), binding(0, &e.ports[0], [0.0, 0.5]));
    d.set_cable_colouring(LineColouring::ByKind);
    d.refresh_cable_colours();
    (d, hdmi, usb)
}

fn is_of(d: &DrawingDoc, id: &str, group: HueGroup) -> bool {
    cable_palette(&HUE_DEFAULTS)[hue_places(group)].contains(&d.scene.cable_colours[id])
}

fn bind(d: &mut DrawingDoc, id: &str, end: &str, to: Value) {
    d.scene.elements.iter_mut().find(|e| e.id == id).unwrap().extra.insert(end.into(), to);
}

fn legend(d: &DrawingDoc) -> Vec<String> {
    d.line_legend(false).into_iter().map(|row| row.1).collect()
}

// spec: DRAW-056, SHAPE-107
#[test]
fn draw_056_a_cable_has_a_shade_of_its_kind_and_the_legend_names_the_hues_in_use() {
    let (mut d, hdmi, usb) = two_kinds();
    assert!(is_of(&d, &hdmi, HueGroup::Picture) && is_of(&d, &usb, HueGroup::Usb));
    assert_eq!(legend(&d), [crate::i18n::tr("drawing-cables-picture"), crate::i18n::tr("drawing-cables-usb")]);
    d.set_cable_colouring(LineColouring::Own);
    d.refresh_cable_colours();
    assert!(legend(&d).is_empty() && !is_of(&d, &usb, HueGroup::Usb));
    d.set_cable_colouring(LineColouring::Off);
    assert!(d.scene.cable_colours.is_empty() && legend(&d).is_empty());
}

// spec: DRAW-056, SHAPE-107
#[test]
fn draw_056_a_cable_that_changes_its_kind_takes_the_new_hue_and_undo_brings_the_old_one() {
    let (mut d, hdmi, _) = two_kinds();
    let before = d.scene.cable_colours[&hdmi];
    d.begin_step();
    // the far end is pulled off its port: the cable is of the kind of the near one
    bind(&mut d, &hdmi, "startBinding", Value::Null);
    d.lines_changed();
    d.refresh_cable_colours();
    assert_eq!(d.scene.cable_colours[&hdmi], before, "one port left, the same kind");
    let c = of_kind(&mut d, 1600.0, "g5", "ethernet");
    bind(&mut d, &hdmi, "endBinding", binding(0, &c.ports[0], [0.0, 0.5]));
    d.lines_changed();
    d.refresh_cable_colours();
    assert!(is_of(&d, &hdmi, HueGroup::Network));
    d.undo();
    d.refresh_cable_colours();
    assert!(is_of(&d, &hdmi, HueGroup::Picture));
}

// spec: DRAW-056, SHAPE-107
#[test]
fn draw_056_another_table_of_colours_shows_at_once_without_a_new_assignment() {
    let (mut d, hdmi, _) = two_kinds();
    d.cable_settings(true, true, HUE_DEFAULTS);
    d.refresh_cable_colours();
    let (before, assigned) = (d.scene.cable_colours[&hdmi], d.cables.assigned);
    d.cable_settings(true, true, [[0, 0, 0]; 9]);
    d.refresh_cable_colours();
    let now = d.scene.cable_colours[&hdmi];
    assert_ne!(now, before);
    assert!(now.iter().all(|[r, g, b]| r.abs_diff(*g) <= 1 && g.abs_diff(*b) <= 1), "{now:?}");
    assert_eq!(d.cables.assigned, assigned);
}

// spec: DRAW-056
#[test]
fn draw_056_the_settings_say_how_a_drawing_begins_and_only_then() {
    let mut d = open("a.excalidraw", "");
    d.cable_settings(true, true, HUE_DEFAULTS);
    assert_eq!(d.cable_colouring(), LineColouring::ByKind);
    assert_eq!(d.take_cable_choice(), None, "nobody chose");
    d.toggle_cable_colours();
    d.cable_settings(true, true, HUE_DEFAULTS);
    assert_eq!(d.cable_colouring(), LineColouring::Off, "the view keeps its own");
    assert_eq!(d.take_cable_choice(), Some((false, true)));
    let mut d = open("b.excalidraw", "");
    d.cable_settings(false, true, HUE_DEFAULTS);
    d.toggle_cable_colours();
    assert_eq!(d.cable_colouring(), LineColouring::ByKind, "the last way");
}

// spec: DRAW-056
#[test]
fn draw_056_an_export_in_one_hue_per_kind_has_the_shades_of_the_light_canvas() {
    use crate::pdf::export::{export_drawing, ExportOptions};
    let (d, hdmi, usb) = two_kinds();
    let scene = d.scene_as_closed();
    let bytes = export_drawing(&scene, "Cables", &ExportOptions::for_drawing(&scene), &Default::default()).unwrap();
    let written = contents(&bytes);
    for id in [hdmi, usb] {
        let [r, g, b] = d.scene.cable_colours[&id][0].map(|c| f32::from(c) / 255.0);
        assert!(written.contains(&format!("{r:.3} {g:.3} {b:.3} RG")), "{id}");
    }
}

/// The inflated content streams of a PDF, joined.
fn contents(bytes: &[u8]) -> String {
    let find = |needle: &[u8], from: usize| bytes[from..].windows(needle.len()).position(|w| w == needle).map(|p| from + p);
    let mut out = String::new();
    let mut at = 0;
    while let Some(start) = find(b"stream\n", at).map(|p| p + 7) {
        let Some(end) = find(b"\nendstream", start) else { break };
        out.push_str(&String::from_utf8_lossy(&crate::pdf::write::inflate(&bytes[start..end])));
        at = end + b"\nendstream".len();
    }
    out
}

// spec: DRAW-056
#[test]
fn draw_056_the_order_of_the_elements_changes_nothing() {
    let (mut d, ..) = two_kinds();
    let one = d.scene.cable_colours.clone();
    d.scene.elements.reverse();
    d.lines_changed();
    d.set_cable_colouring(LineColouring::Off);
    d.set_cable_colouring(LineColouring::ByKind);
    d.refresh_cable_colours();
    assert_eq!(d.scene.cable_colours, one);
}

// spec: DRAW-056
#[test]
fn draw_056_the_kinds_are_read_once_however_many_cables_there_are() {
    for n in [8, 16] {
        let mut d = open("a.excalidraw", "");
        let (a, b) = (of_kind(&mut d, 0.0, "g1", "hdmi"), of_kind(&mut d, 400.0, "g2", "hdmi"));
        for i in 0..n {
            cable(&mut d, &a, &b, 10.0 + i as f32 * 5.0);
        }
        d.lines_changed();
        let reads = d.reads.get();
        d.set_cable_colouring(LineColouring::ByKind);
        d.refresh_cable_colours();
        assert_eq!((d.scene.cable_colours.len(), d.reads.get() - reads), (n, 1));
        // the legend names a hue once, however many cables have it
        assert_eq!(legend(&d), [crate::i18n::tr("drawing-cables-picture")]);
    }
}

// spec: DRAW-056
#[test]
fn draw_056_the_button_and_its_arrow_choose_the_way_and_leave_the_drawing_as_it_is() {
    let (mut d, hdmi, _) = two_kinds();
    d.set_cable_colouring(LineColouring::Off);
    d.take_cable_choice();
    let mut h = H::new();
    h.settle(&mut d);
    let before = (d.file_text().unwrap(), d.dirty, Document::history(&d));
    h.click(&mut d, "cable-colours:arrow");
    h.settle(&mut d);
    h.click(&mut d, "cable-colours:kind");
    h.settle(&mut d);
    assert_eq!(d.cable_colouring(), LineColouring::ByKind);
    assert!(is_of(&d, &hdmi, HueGroup::Picture));
    assert_eq!(d.take_cable_choice(), Some((true, true)));
    for want in [LineColouring::Off, LineColouring::ByKind] {
        h.click(&mut d, "cable-colours");
        h.settle(&mut d);
        assert_eq!(d.cable_colouring(), want);
    }
    assert_eq!((d.file_text().unwrap(), d.dirty, Document::history(&d)), before);
}

// spec: DRAW-056, DRAW-048
#[test]
fn draw_056_the_legend_covers_no_bar_and_takes_only_the_clicks_on_itself() {
    let (mut d, ..) = two_kinds();
    let other = add(&mut d, "rectangle", (0.0, 400.0), (40.0, 40.0));
    d.lines_changed();
    let mut h = H::new();
    h.settle(&mut d);
    let rect = |d: &DrawingDoc, key: &str| d.ed.ui_rects.iter().find(|r| r.0 == key).map(|r| r.1).unwrap();
    let legend = rect(&d, "legend");
    for bar in ["bar:zoom", "bar:arrange"] {
        assert!(!legend.intersects(rect(&d, bar)), "{bar}");
    }
    d.ed.selection = vec![other.clone()];
    h.click(&mut d, "legend");
    assert_eq!(d.ed.selection, [other], "a click on the legend does not reach the canvas");
}
