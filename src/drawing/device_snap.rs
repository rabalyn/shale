//! What a connection end snaps to in a drawing with devices (DRAW-037). The rules are those of [`crate::shapes::snap`]; here the
//! boxes of the devices are taken from the drawing, its other shapes are offered after the ports, and a device's own texts, which only
//! this format knows, are no target either. The devices are those [`board`] reads from the labels; nothing is guessed by look. They are
//! kept while only lines change, as the pointer asks on every frame; the board itself is read once per state (`DrawingDoc::reading`).
//! A drawing without devices snaps as ever (DRAW-003). (A child module of `drawing`.)

use super::*;
use crate::diagram_canvas::{snap, SnapShape, SNAP_REACH_PX};
use crate::shapes::board_file::Point;
use crate::shapes::snap::{self as rules, Aim, Edges};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct DeviceParts {
    /// by the element of a port: the box of its device's body
    pub(super) ports: HashMap<String, Rect>,
    /// the texts of devices and the cells of slots
    no_target: HashSet<String>,
    /// the group of each device
    pub(super) groups: HashSet<String>,
}

fn edges(r: Rect) -> Edges {
    Edges { left: r.min.x, top: r.min.y, right: r.max.x, bottom: r.max.y }
}

fn point(p: Pos2) -> Point {
    Point { x: p.x, y: p.y }
}

fn read(scene: &Scene, known: &document::Known) -> DeviceParts {
    let boxes: HashMap<&str, Rect> = scene.shown().map(|e| (e.id.as_str(), e.bounds())).collect();
    let mut parts = DeviceParts::default();
    let targets = rules::targets(&known.board.pages[0], |number, device| {
        let own = known.parts.get(number)?;
        let body = *boxes.get(device.handle.raw())?;
        parts.groups.insert(own.group.clone());
        parts.no_target.extend(own.texts.iter().map(|t| t.1.clone()));
        Some(edges(body))
    });
    let rect = |b: Edges| Rect { min: Pos2::new(b.left, b.top), max: Pos2::new(b.right, b.bottom) };
    parts.ports.extend(targets.ports.iter().map(|(port, body)| (port.raw().to_string(), rect(*body))));
    parts.no_target.extend(targets.barred.iter().map(|cell| cell.raw().to_string()));
    parts
}

impl DrawingDoc {
    pub(super) fn devices(&self) -> &DeviceParts {
        self.devices.get_or_init(|| read(&self.scene, self.reading()))
    }

    /// Where an end on the port `e` sits: the edge middle of the port on the side of the body's box that [`rules::port_side`] says.
    pub(super) fn port_end(&self, e: &Element) -> Option<([f32; 2], Pos2)> {
        let body = *self.devices().ports.get(&e.id)?;
        let ratio = rules::port_side(point(e.bounds().center()), edges(body));
        Some((ratio, anchor_point(e.bounds(), ratio)))
    }

    /// The anchor near `p` that a connection end would snap to: (element, `fixedPoint`, place).
    pub(super) fn find_snap(&self, p: Pos2, exclude: Option<&str>) -> Option<(String, [f32; 2], Pos2)> {
        let parts = self.devices();
        let reach = SNAP_REACH_PX / self.ed.camera.zoom;
        let ports = self.scene.shown().filter(|e| parts.ports.contains_key(&e.id) && is_bindable(e));
        match rules::aim(point(p), reach, ports.map(|e| (e, edges(e.bounds()), Some(e.id.as_str()) == exclude))) {
            Aim::Port(e) => return self.port_end(e).map(|(ratio, point)| (e.id.clone(), ratio, point)),
            Aim::Nothing => return None,
            Aim::Others => {}
        }
        let target = |e: &&Element| is_bindable(e) && Some(e.id.as_str()) != exclude && !parts.ports.contains_key(&e.id) && !parts.no_target.contains(&e.id);
        let shapes = self.scene.shown().filter(target).map(|e| SnapShape { id: &e.id, kind: &e.kind, rect: e.bounds(), hit: hit(e, p, 0.0) });
        snap(shapes, p, self.ed.camera.zoom).map(|s| (s.id, s.ratio, s.point))
    }
}
