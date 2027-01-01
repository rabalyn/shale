//! What an open drawing with devices shows otherwise than its file says (DRAW-057): from far away the picture and the name of a
//! device, large, in place of its texts; the tints of the signal way switched off; and the mark and tint of a device that can be
//! either, by its cables (SHAPE-109). Only the painter asks it: the elements, the undo steps, clicks and exports know nothing of it.
//! The parts are those of the labels, handed to [`crate::shapes`] as plain data. (A child module of `drawing`.)

use super::shape_insert::width_of;
use super::*;
use crate::shapes::label::TextLabel;
use crate::shapes::{by_cables, far_holds, far_layout, mark, tint, FarDevice, Stroke as Drawn, Way, FAR_MARK, MARK_REACH, SMALL_SIZE};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// For an element by its id, what is painted in its place; nothing for one that is left out.
pub(super) type Seen = HashMap<String, Rc<[Element]>>;

pub(super) fn instead<'a>(seen: &'a Seen, e: &'a Element) -> &'a [Element] {
    seen.get(&e.id).map_or(std::slice::from_ref(e), |shown| shown)
}

type Changes = Vec<(String, Rc<[Element]>)>;

/// The changes of one device, kept while the drawing and the place of its body stay.
struct Kept {
    at: [u32; 4],
    /// from near and far: its tint, and the mark of one that can be either
    near: Changes,
    /// worked out when it is first seen from far away
    far: Option<Changes>,
}

/// The view's own state of one open drawing.
#[derive(Default)]
pub(super) struct Far {
    /// the tints are switched off
    plain: bool,
    /// the switch was used, for the settings
    chosen: bool,
    /// the revision, the number of elements and `plain` that what follows was worked out for
    key: Option<(u64, usize, bool)>,
    /// by element id: its place in the scene
    places: HashMap<String, usize>,
    /// by device: where one that can be either stands
    ways: Vec<Option<Way>>,
    devices: HashMap<usize, Kept>,
    /// the bodies of the devices that were seen from far away in the last picture
    were_far: HashSet<String>,
    seen: Seen,
    /// how often a device was laid out for the far view
    #[cfg(test)]
    pub(super) laid_out: usize,
}

impl Far {
    pub(super) fn seen(&self) -> &Seen {
        &self.seen
    }

    pub(super) fn tints(&self) -> bool {
        !self.plain
    }

    pub(super) fn toggle_tints(&mut self) {
        self.plain = !self.plain;
        self.chosen = true;
    }
}

/// The parts of one device as elements of the scene.
struct Parts<'a> {
    body: &'a Element,
    name: Option<&'a Element>,
    /// the article, the texts at the ports and the headings with their lines
    words: Vec<&'a Element>,
    picture: Vec<&'a Element>,
    mark: Vec<&'a Element>,
    /// the dots of the ports and the cells of slots
    taken: Vec<&'a Element>,
    /// the height of the largest text at a port
    port_text: f32,
}

fn boxed(r: Rect) -> [f32; 4] {
    [r.min.x, r.min.y, r.max.x, r.max.y]
}

fn bits(r: Rect) -> [u32; 4] {
    boxed(r).map(f32::to_bits)
}

/// A copy of `e`, `k` times as large and as far from `from` as it was, then moved to `to`.
fn moved(e: &Element, from: Pos2, to: Pos2, k: f32) -> Element {
    let mut copy = e.clone();
    let k = f64::from(k);
    copy.x = f64::from(to.x) + (e.x - f64::from(from.x)) * k;
    copy.y = f64::from(to.y) + (e.y - f64::from(from.y)) * k;
    (copy.width, copy.height) = (e.width * k, e.height * k);
    copy.points = e.points.iter().map(|p| [p[0] * k, p[1] * k]).collect();
    copy
}

/// A stroke of a mark as an element to be painted, never put into the scene: filled with the ink of the body.
fn mark_stroke(body: &Element, stroke: &Drawn, at: Pos2) -> Element {
    let mut e = body.clone();
    let place = |x: f32, y: f32| at + Vec2::new(x, y);
    e.points = Vec::new();
    match *stroke {
        Drawn::Rect(x, y, w, h) | Drawn::Ellipse(x, y, w, h) => {
            e.kind = if matches!(stroke, Drawn::Rect(..)) { "rectangle" } else { "ellipse" }.into();
            let corner = place(x, y);
            (e.x, e.y) = (f64::from(corner.x), f64::from(corner.y));
            (e.width, e.height) = (f64::from(w), f64::from(h));
        }
        Drawn::Line(points) | Drawn::Polygon(points) => {
            let mut abs: Vec<Pos2> = points.iter().map(|&[x, y]| place(x, y)).collect();
            if matches!(stroke, Drawn::Polygon(_)) {
                abs.extend(abs.first().copied());
            }
            e.kind = "line".into();
            set_abs_points(&mut e, &abs);
        }
    }
    e.background_color = e.stroke_color.clone();
    e.fill_style = "solid".into();
    e.stroke_width = 1.0;
    e.stroke_style = "solid".into();
    e.roughness = 0.0;
    e.angle = 0.0;
    e.extra = Default::default();
    e
}

/// The body in another colour and the marks on it, if anything differs from the file.
fn near_changes(parts: &Parts, plain: bool, way: Option<Way>) -> Changes {
    // one with a picture and without a mark can be either (SHAPE-109): its place is that of its cables
    let either = !parts.picture.is_empty() && parts.mark.is_empty();
    let way = way.filter(|_| either);
    let now = parts.body.background_color.as_str();
    // only a tint of ours is taken away or given: a colour a person chose stays
    let tinted = [Way::Source, Way::Between, Way::Sink, Way::Support].into_iter().any(|w| tint(w) == now);
    let colour = match way {
        Some(way) if !plain && now == tint(Way::Both) => Some(tint(way)),
        _ => (plain && tinted).then_some(tint(Way::Both)),
    };
    let marks = way.and_then(mark);
    if colour.is_none() && marks.is_none() {
        return Vec::new();
    }
    let mut body = parts.body.clone();
    if let Some(colour) = colour {
        body.background_color = colour.into();
    }
    let at = parts.body.bounds().min - Vec2::splat(MARK_REACH);
    let strokes: Vec<Element> = marks.into_iter().map(|s| mark_stroke(parts.body, s, at)).collect();
    vec![(parts.body.id.clone(), std::iter::once(body).chain(strokes).collect())]
}

/// The texts left out, the name large, the picture and the mark in their new places; nothing where the device cannot be shown so.
fn far_changes(parts: &Parts, name: &str, near: &Changes, ctx: &egui::Context) -> Changes {
    let Some(text) = parts.name else { return Vec::new() };
    let body = parts.body.bounds();
    let strokes = parts.picture.iter().map(|e| e.bounds()).reduce(Rect::union);
    let either = near.iter().any(|(_, shown)| shown.len() > 1);
    let taken: Vec<[f32; 4]> = parts.taken.iter().map(|e| boxed(e.bounds())).collect();
    let device = FarDevice { body: boxed(body), taken: &taken, name, picture: strokes.map(|r| [r.width(), r.height()]), mark: either || !parts.mark.is_empty() };
    let family = font_family_of(text);
    let Some(layout) = far_layout(&device, &|line: &str, size: f32| width_of(ctx, family, line, size)) else { return Vec::new() };
    let gone = |e: &&Element| (e.id.clone(), Rc::from(Vec::new()));
    let mut changes: Changes = parts.words.iter().map(gone).collect();
    let mut large = text.clone();
    let [x, y, w, h] = layout.name.map(f64::from);
    (large.x, large.y, large.width, large.height) = (x, y, w, h);
    large.text = Some(layout.lines.join("\n"));
    large.font_size = Some(f64::from(layout.size));
    large.extra.insert("textAlign".into(), serde_json::json!("center"));
    changes.push((text.id.clone(), Rc::from(vec![large])));
    match (layout.picture, strokes) {
        (Some([x, y, width, _]), Some(from)) => {
            let k = width / from.width();
            changes.extend(parts.picture.iter().map(|e| (e.id.clone(), Rc::from(vec![moved(e, from.min, Pos2::new(x, y), k)]))));
        }
        _ => changes.extend(parts.picture.iter().map(gone)),
    }
    let larger = |e: &Element| moved(e, body.min, body.min, FAR_MARK);
    changes.extend(parts.mark.iter().map(|e| (e.id.clone(), Rc::from(vec![larger(e)]))));
    // the mark of one that can be either hangs on its body
    changes.extend(near.iter().filter(|(_, shown)| shown.len() > 1).map(|(id, shown)| (id.clone(), shown.iter().take(1).cloned().chain(shown.iter().skip(1).map(larger)).collect())));
    changes
}

impl DrawingDoc {
    /// The tints as the settings have them.
    pub(crate) fn set_signal_tints(&mut self, on: bool) {
        self.far.plain = !on;
    }

    /// Whether the tints are on, once after the switch was used.
    pub(crate) fn take_tint_choice(&mut self) -> Option<bool> {
        std::mem::take(&mut self.far.chosen).then(|| self.far.tints())
    }

    /// Works out what the next picture of the board shows otherwise than the file says, for the devices within `clip`.
    pub(super) fn refresh_far(&mut self, ctx: &egui::Context, view: &View, clip: Rect) {
        let mut far = std::mem::take(&mut self.far);
        self.look_at_devices(&mut far, ctx, view, clip);
        self.far = far;
    }

    fn look_at_devices(&self, far: &mut Far, ctx: &egui::Context, view: &View, clip: Rect) {
        far.seen.clear();
        let known = self.reading();
        let page = &known.board.pages[0];
        if page.devices.is_empty() {
            return;
        }
        let key = (self.revision, self.scene.elements.len(), far.plain);
        if far.key != Some(key) {
            far.key = Some(key);
            far.devices.clear();
            far.places = self.scene.elements.iter().enumerate().filter(|(_, e)| !e.is_deleted).map(|(i, e)| (e.id.clone(), i)).collect();
            far.ways = by_cables(page);
        }
        for (i, device) in page.devices.iter().enumerate() {
            let Some(body) = far.places.get(device.handle.raw()).map(|&n| &self.scene.elements[n]) else { continue };
            let r = body.bounds().expand(MARK_REACH * FAR_MARK);
            if !clip.intersects(Rect::from_min_max(view.to_screen(r.min), view.to_screen(r.max))) {
                continue;
            }
            let parts = self.parts_of(far, i, body);
            let edited = self.ed.editing_text.as_ref().is_some_and(|id| *id == body.id || known.parts[i].texts.iter().any(|(_, t)| t == id));
            let is_far = !edited && far_holds(parts.port_text, view.zoom, far.were_far.contains(&body.id));
            if is_far {
                far.were_far.insert(body.id.clone());
            } else if !edited {
                far.were_far.remove(&body.id);
            }
            let at = bits(body.bounds());
            let way = far.ways.get(i).copied().flatten();
            let plain = far.plain;
            if far.devices.get(&i).is_none_or(|k| k.at != at) {
                far.devices.insert(i, Kept { at, near: near_changes(&parts, plain, way), far: None });
            }
            let Some(kept) = far.devices.get_mut(&i) else { continue };
            far.seen.extend(kept.near.iter().cloned());
            if is_far {
                if kept.far.is_none() {
                    #[cfg(test)]
                    {
                        far.laid_out += 1;
                    }
                    kept.far = Some(far_changes(&parts, device.name.as_deref().unwrap_or_default(), &kept.near, ctx));
                }
                far.seen.extend(kept.far.iter().flatten().cloned());
            }
        }
    }

    /// The elements of the device `i` of the reading, whose body is `body`.
    fn parts_of<'a>(&'a self, far: &Far, i: usize, body: &'a Element) -> Parts<'a> {
        let known = self.reading();
        let device = &known.board.pages[0].devices[i];
        let element = |id: &str| far.places.get(id).map(|&n| &self.scene.elements[n]);
        let mut parts = Parts { body, name: None, words: Vec::new(), picture: Vec::new(), mark: Vec::new(), taken: Vec::new(), port_text: 0.0 };
        for (label, id) in &known.parts[i].texts {
            let Some(e) = element(id) else { continue };
            match label {
                TextLabel::Name => parts.name = Some(e),
                TextLabel::Picture => parts.picture.push(e),
                TextLabel::Mark => parts.mark.push(e),
                TextLabel::Port { .. } => {
                    parts.port_text = parts.port_text.max(e.letter_size());
                    parts.words.push(e);
                }
                // the name of a slot stays with its cell
                TextLabel::Slot(_) => {}
                TextLabel::Article | TextLabel::Run { .. } => parts.words.push(e),
            }
        }
        if parts.port_text <= 0.0 {
            parts.port_text = SMALL_SIZE;
        }
        let ports = device.ports.iter().map(|p| p.handle.raw());
        parts.taken = ports.chain(device.slots.iter().map(|s| s.handle.raw())).filter_map(element).collect();
        parts
    }
}

#[cfg(test)]
#[path = "far_tests.rs"]
mod tests;
