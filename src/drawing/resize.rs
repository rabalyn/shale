//! What keeps its form when a selection of a drawing is resized (DRAW-054): a device made from a shape and a picture keep width to
//! height, and the parts of a whole device follow a resize without being stretched. (A child module of `drawing`.)

use super::*;
use crate::diagram_canvas::Keep;
use crate::shapes::board::Area;
use crate::shapes::label::TextLabel;
use std::collections::{HashMap, HashSet};

/// The smallest font a text of a device gets, and the smallest side of its body, in points.
const LEAST_POINTS: f64 = 4.0;

/// How near the middle of a dot is to an edge of its body when it sits on it.
const ON_EDGE: f32 = 0.6;

/// Where a part of a device goes when the device is resized.
#[derive(Clone, Copy)]
pub(super) struct Tie {
    /// the point it keeps its place to
    pub(super) at: [f64; 2],
    /// its middle, or the ends of a line, goes with the width as the ports do: the heading of a run along the top or bottom
    pub(super) across: bool,
}

/// What a resize must keep of the elements it began with.
#[derive(Default)]
pub(super) struct KeptForm {
    pub(super) keep: Keep,
    /// the ports, texts and headings of whole devices
    tied: HashMap<String, Tie>,
}

impl KeptForm {
    pub(super) fn tied(&self, id: &str) -> Option<Tie> {
        self.tied.get(id).copied()
    }
}

fn centre(e: &Element) -> [f64; 2] {
    [e.x + e.width / 2.0, e.y + e.height / 2.0]
}

/// The element `e` as `orig` was, scaled by `s` about the point `from`, which has moved to `to`: nothing of it is stretched. With
/// `width`, what a resize makes of a place along x, its middle or the ends of its line go there instead.
pub(super) fn follow(e: &mut Element, orig: &Element, from: [f64; 2], to: [f64; 2], s: f64, width: Option<&dyn Fn(f64) -> f64>) {
    let moved = |p: [f64; 2]| [width.map_or_else(|| to[0] + (p[0] - from[0]) * s, |x| x(p[0])), to[1] + (p[1] - from[1]) * s];
    if orig.is_linear() && !orig.points.is_empty() {
        let points: Vec<Pos2> = orig.points.iter().map(|p| moved([orig.x + p[0], orig.y + p[1]])).map(|p| Pos2::new(p[0] as f32, p[1] as f32)).collect();
        set_abs_points(e, &points);
        return;
    }
    let mut s = s;
    if orig.kind == "text" {
        let was = orig.font_size.unwrap_or(20.0);
        let size = (was * s).clamp(LEAST_POINTS, 400.0);
        e.font_size = Some(size);
        s = size / was;
    }
    let c = moved(centre(orig));
    e.width = orig.width * s;
    e.height = orig.height * s;
    e.x = c[0] - e.width / 2.0;
    e.y = c[1] - e.height / 2.0;
}

/// Whether the middle `dot` lies on the top or bottom edge of the body `area`, and on neither side of it.
fn on_top_or_bottom(area: Area, dot: [f64; 2]) -> bool {
    let near = |v: f64, edge: f32| (v as f32 - edge).abs() < ON_EDGE;
    (near(dot[1], area.y) || near(dot[1], area.y + area.h)) && !near(dot[0], area.x) && !near(dot[0], area.x + area.w)
}

impl DrawingDoc {
    /// What the held elements keep. A held part of a device means that all of it is held (DRAW-055).
    pub(super) fn form_of_held(&self) -> KeptForm {
        let held: HashMap<&str, &Element> = self.held.iter().map(|e| (e.id.as_str(), e)).collect();
        let mut form = KeptForm::default();
        form.keep.proportions = self.held.iter().any(|e| e.kind == "image");
        let known = self.reading();
        for (device, parts) in known.board.pages[0].devices.iter().zip(&known.parts) {
            if !held.contains_key(device.handle.raw()) {
                continue;
            }
            let mut dots = HashMap::new();
            for port in &device.ports {
                if let Some(dot) = held.get(port.handle.raw()) {
                    form.tied.insert(dot.id.clone(), Tie { at: centre(dot), across: false });
                    dots.entry((port.id.slot.as_deref(), port.id.port.as_str())).or_insert(centre(dot));
                }
            }
            // the strokes of the picture stay together round its middle, those of the mark at the corner of the body (SHAPE-110)
            let strokes = parts.texts.iter().filter(|(label, _)| *label == TextLabel::Picture).filter_map(|(_, id)| held.get(id.as_str()));
            let middle = strokes.map(|e| e.bounds()).fold(Rect::NOTHING, Rect::union).center();
            let mut smallest = f64::INFINITY;
            for (label, id) in &parts.texts {
                let Some(e) = held.get(id.as_str()) else { continue };
                if e.kind == "text" {
                    smallest = smallest.min(e.font_size.unwrap_or(20.0));
                }
                let dot = match label {
                    TextLabel::Port { port, slot } | TextLabel::Run { port, slot } => dots.get(&(slot.as_deref(), port.as_str())).copied(),
                    TextLabel::Picture => Some([f64::from(middle.x), f64::from(middle.y)]),
                    TextLabel::Mark => Some([f64::from(device.area.x), f64::from(device.area.y)]),
                    TextLabel::Name | TextLabel::Article | TextLabel::Slot(_) => None,
                };
                // only where the dot lies on the body decides how the heading of its run is laid out; nothing is written from it
                let across = matches!(label, TextLabel::Run { .. }) && dot.is_some_and(|d| on_top_or_bottom(device.area, d));
                form.tied.insert(e.id.clone(), Tie { at: dot.unwrap_or_else(|| centre(e)), across });
            }
            let side = f64::from(device.area.w.min(device.area.h));
            let least = (LEAST_POINTS / smallest).max(LEAST_POINTS / side).min(1.0);
            form.keep.proportions = true;
            form.keep.least = form.keep.least.max(least as f32);
        }
        form
    }

    /// The dots of a device grow by the smaller factor, so the box around the selection would leave its fixed corner: put it back.
    pub(super) fn keep_the_fixed_corner(&mut self, anchor: Pos2) {
        if self.kept_form.tied.is_empty() {
            return;
        }
        let ids: HashSet<&str> = self.held.iter().map(|e| e.id.as_str()).collect();
        let was = self.held.iter().map(Element::bounds).fold(Rect::NOTHING, Rect::union);
        let now = self.scene.elements.iter().filter(|e| ids.contains(e.id.as_str())).map(Element::bounds).fold(Rect::NOTHING, Rect::union);
        let dx = if anchor.x <= was.center().x { was.min.x - now.min.x } else { was.max.x - now.max.x };
        let dy = if anchor.y <= was.center().y { was.min.y - now.min.y } else { was.max.y - now.max.y };
        for e in self.scene.elements.iter_mut().filter(|e| ids.contains(e.id.as_str())) {
            e.x += f64::from(dx);
            e.y += f64::from(dy);
        }
    }
}
