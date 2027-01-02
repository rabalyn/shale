//! Drawing editor extras (a child module of `drawing`, so it can use the editor's internals):
//! - centred labels inside shapes (Excalidraw "bound text": a text element with `containerId`),
//! - connections that snap to a shape's anchor points and stay attached when the shape moves
//!   (`startBinding` / `endBinding` with a `fixedPoint`, plus the shape's `boundElements`),
//! - the choice of line endings (arrowheads), dash patterns and fonts,
//! - the style panel and the arrange / spread buttons.

use super::*;
use crate::diagram_canvas::arrange::{self as rules, TidyEnd};
use crate::diagram_canvas::points::carry_bends;
use crate::diagram_canvas::{curve, Cable};
use crate::i18n::tr;
use eframe::egui::text::LayoutJob;
use eframe::egui::{Align, FontFamily};
use std::collections::{HashMap, HashSet};

/// An end to re-anchor: the line, whether it is the start, the shape and the anchor ratios.
type BindingFix = (String, bool, String, [f32; 2]);

/// Excalidraw font ids: 1 Virgil (hand-drawn), 5 Excalifont (hand-drawn), 2 normal, 3 code.
pub fn font_id_for(family: u64, size: f32) -> FontId {
    match family {
        2 | 6 => FontId::proportional(size),
        3 | 8 => FontId::monospace(size),
        _ => FontId::new(size, FontFamily::Name(crate::theme::HAND_FONT.into())),
    }
}

pub fn font_family_of(e: &Element) -> u64 {
    e.extra.get("fontFamily").and_then(|v| v.as_u64()).unwrap_or(1)
}

pub fn text_align_of(e: &Element) -> Align {
    match e.extra.get("textAlign").and_then(|v| v.as_str()) {
        Some("center") => Align::Center,
        Some("right") => Align::RIGHT,
        _ => Align::LEFT,
    }
}

pub fn container_of(e: &Element) -> Option<String> {
    e.extra.get("containerId").and_then(|v| v.as_str()).map(|s| s.to_string())
}

/// Shapes that can hold a label and take connections.
pub fn is_shape(e: &Element) -> bool {
    matches!(e.kind.as_str(), "rectangle" | "diamond" | "ellipse")
}

/// Lines and arrows: paths whose ends can be attached to shapes and that can hold a label.
pub fn is_connector(e: &Element) -> bool {
    matches!(e.kind.as_str(), "line" | "arrow")
}

/// A line whose last point is on its first one: a loop, which can be filled.
pub fn is_closed_line(e: &Element) -> bool {
    e.kind == "line" && e.points.len() > 3 && {
        let (a, b) = (e.points[0], e.points[e.points.len() - 1]);
        (a[0] - b[0]).hypot(a[1] - b[1]) < 1.0
    }
}

/// Elements that can hold a bound label: shapes, lines and arrows.
pub fn is_labelable(e: &Element) -> bool {
    is_shape(e) || is_connector(e)
}

/// Where the label of an element is centred: for an open line or arrow the middle of its path (as painted, so turned with it),
/// for a curved one the place of DRAW-065; else the middle of its box.
pub fn label_center(e: &Element) -> Pos2 {
    if !is_connector(e) {
        return e.bounds().center();
    }
    if is_closed_line(e) {
        // the middle of the box of its points, which is the file's `width` and `height` (a curve bows past it), turned as the line is
        return rotate_about(e.points_box().center(), e.bounds().center(), e.angle as f32);
    }
    let at = if is_curved(e) { curve::label_point(&turned_points(e)) } else { path_midpoint(&linear_points(e)) };
    at.unwrap_or_else(|| e.bounds().center())
}

/// Elements connections can attach to: shapes and free-standing text.
pub fn is_bindable(e: &Element) -> bool {
    is_shape(e) || (e.kind == "text" && container_of(e).is_none())
}

/// Text layout used for both measuring and painting. `wrap` in screen points.
pub fn text_job(e: &Element, zoom: f32, color: Color32, wrap: Option<f32>) -> LayoutJob {
    let size = (e.letter_size() * zoom).clamp(1.0, 2000.0);
    let mut job = LayoutJob::simple(e.text.clone().unwrap_or_default(), font_id_for(font_family_of(e), size), color, wrap.unwrap_or(f32::INFINITY));
    job.halign = text_align_of(e);
    job
}

/// (shape id, anchor fraction) of a connection end.
pub fn binding_of(e: &Element, key: &str) -> Option<(String, Option<[f32; 2]>)> {
    let b = e.extra.get(key)?;
    let id = b.get("elementId")?.as_str()?.to_string();
    let fp = b.get("fixedPoint").and_then(|v| v.as_array()).and_then(|a| Some([a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32]));
    Some((id, fp))
}

impl DrawingDoc {
    /// Short state summary (testing aid).
    pub fn debug_state(&self) -> String {
        let drag = match &self.ed.drag {
            Drag::None => "none",
            Drag::Create { .. } => "create",
            Drag::Endpoint { .. } => "endpoint",
            Drag::Move(_) => "move",
            Drag::Resize { .. } => "resize",
            Drag::Marquee { .. } => "marquee",
            Drag::Pan => "pan",
            _ => "other",
        };
        let lines: Vec<String> =
            self.scene.live().filter(|e| e.is_linear()).map(|e| format!("{}->{}", binding_of(e, "startBinding").map(|b| b.0).unwrap_or("-".into()), binding_of(e, "endBinding").map(|b| b.0).unwrap_or("-".into()))).collect();
        format!("tool={:?} drag={drag} elements={} selected={} lines={lines:?}", self.ed.tool, self.scene.live().count(), self.ed.selection.len())
    }

    // ------------------------------------------------------------------ labels

    pub(super) fn label_of(&self, container: &str) -> Option<String> {
        self.scene.live().find(|e| e.kind == "text" && container_of(e).as_deref() == Some(container)).map(|e| e.id.clone())
    }

    /// Keep labels centred in their shapes and on the middle of their lines and arrows (and remove
    /// labels whose container is gone). A shape's label wraps inside the shape, others do not.
    pub(super) fn sync_labels(&mut self, ctx: &egui::Context) -> bool {
        let shapes: HashMap<String, Option<(Pos2, Option<f32>)>> = self
            .scene
            .live()
            .filter(|e| is_labelable(e))
            .map(|e| {
                let wrap = is_shape(e).then(|| (e.bounds().width() - 16.0).max(20.0));
                (e.id.clone(), e.in_reach().then(|| (label_center(e), wrap)))
            })
            .collect();
        let editing = self.ed.editing_text.clone();
        let mut written = false;
        for e in self.scene.elements.iter_mut().filter(|e| !e.is_deleted && e.kind == "text") {
            let Some(cid) = container_of(e) else { continue };
            let Some(shape) = shapes.get(&cid) else {
                if editing.as_deref() != Some(e.id.as_str()) {
                    e.is_deleted = true;
                    written = true;
                }
                continue;
            };
            // a label or a shape out of reach keeps its numbers (DRAW-047)
            let Some((center, wrap)) = shape.as_ref().filter(|_| e.in_reach()) else { continue };
            let job = text_job(e, 1.0, Color32::WHITE, *wrap);
            let size = ctx.fonts_mut(|f| f.layout_job(job)).size();
            let (w, h) = (size.x as f64, size.y as f64);
            let x = center.x as f64 - w / 2.0;
            let y = center.y as f64 - h / 2.0;
            if (e.x - x).abs() > 0.01 || (e.y - y).abs() > 0.01 || (e.width - w).abs() > 0.01 || (e.height - h).abs() > 0.01 {
                e.x = x;
                e.y = y;
                e.width = w;
                e.height = h;
                written = true;
            }
        }
        written
    }

    /// Start editing the label of a shape, line or arrow (creating it if needed).
    pub(super) fn edit_label(&mut self, shape_id: &str) {
        self.snapshot();
        let mut made = None;
        let id = match self.label_of(shape_id) {
            Some(id) => id,
            None => {
                let c = self.scene.elements.iter().find(|e| e.id == shape_id).map(label_center).unwrap_or(Pos2::ZERO);
                let mut t = self.new_element("text", c);
                t.text = Some(String::new());
                t.stroke_color = self.ed.style.text_color.clone();
                t.background_color = self.ed.style.label_bg.clone();
                t.extra.insert("containerId".into(), json!(shape_id));
                t.extra.insert("textAlign".into(), json!("center"));
                t.extra.insert("verticalAlign".into(), json!("middle"));
                let tid = t.id.clone();
                self.scene.elements.push(t);
                if let Some(s) = self.scene.elements.iter_mut().find(|e| e.id == shape_id) {
                    made = Some(s.extra.get("boundElements").cloned());
                    push_bound(s, &tid, "text");
                }
                self.scene_written();
                tid
            }
        };
        self.ed.text_buf = self.scene.elements.iter().find(|e| e.id == id).and_then(|e| e.text.clone()).unwrap_or_default();
        self.open_box(id);
        self.box_edit.made = made;
        self.ed.selection = vec![shape_id.to_string()];
    }

    // ------------------------------------------------------------------ connections

    /// Attach (or detach with None) one end of a line/arrow to a shape anchor.
    pub(super) fn set_binding(&mut self, line_id: &str, start: bool, target: Option<(String, [f32; 2])>) {
        let key = if start { "startBinding" } else { "endBinding" };
        let other_key = if start { "endBinding" } else { "startBinding" };
        let (old, other) = match self.scene.elements.iter().find(|e| e.id == line_id) {
            Some(e) => (binding_of(e, key).map(|b| b.0), binding_of(e, other_key).map(|b| b.0)),
            None => return,
        };
        if let Some(old) = old {
            if other.as_deref() != Some(old.as_str()) && target.as_ref().map(|t| t.0 != old).unwrap_or(true) {
                if let Some(s) = self.scene.elements.iter_mut().find(|e| e.id == old) {
                    remove_bound(s, line_id);
                }
            }
        }
        if let Some(l) = self.scene.elements.iter_mut().find(|e| e.id == line_id) {
            let value = binding_value(l.extra.get(key), target.as_ref());
            l.extra.insert(key.into(), value);
        }
        self.follow.bound(line_id, start, target.is_some());
        if let Some((sid, _)) = target {
            if let Some(s) = self.scene.elements.iter_mut().find(|e| e.id == sid) {
                push_bound(s, line_id, "arrow");
            }
        }
        self.scene_written();
    }

    /// The lines and arrows among `gone`, which were just deleted, leave the lists of the elements they are attached to
    /// (DRAW-068). Entries that name something else stay. Returns the elements whose list changed.
    pub(super) fn unbind_deleted(&mut self, gone: &[String]) -> Vec<String> {
        let gone: HashSet<&str> = gone.iter().map(String::as_str).collect();
        let mut held: HashMap<String, Vec<String>> = HashMap::new();
        for line in self.scene.elements.iter().filter(|e| is_connector(e) && gone.contains(e.id.as_str())) {
            for (shape, _) in ["startBinding", "endBinding"].into_iter().filter_map(|key| binding_of(line, key)) {
                held.entry(shape).or_default().push(line.id.clone());
            }
        }
        let mut changed = Vec::new();
        for e in self.scene.elements.iter_mut() {
            let Some(lines) = held.get(&e.id) else { continue };
            let mut any = false;
            for line in lines {
                any |= remove_bound(e, line);
            }
            if any {
                changed.push(e.id.clone());
            }
        }
        changed
    }

    /// Move the bound ends of lines and arrows along with their shapes (DRAW-003). An end whose shape did not change stays where
    /// it is, whatever its binding says. Returns true if anything moved.
    pub(super) fn update_bindings(&mut self) -> bool {
        let shapes: HashMap<String, (String, Rect)> = self.scene.shown().filter(|e| is_bindable(e)).map(|e| (e.id.clone(), (e.kind.clone(), e.bounds()))).collect();
        // a shape that is there but out of reach was not removed (DRAW-047)
        let unshown: Vec<String> = self.scene.live().filter(|e| !e.in_reach()).map(|e| e.id.clone()).collect();
        let mut any = false;
        let mut freed = false;
        for e in self.scene.elements.iter_mut().filter(|e| !e.is_deleted && e.in_reach() && is_connector(e)) {
            if e.points.len() < 2 {
                continue;
            }
            let mut abs: Vec<Pos2> = e.points.iter().map(|p| Pos2::new((e.x + p[0]) as f32, (e.y + p[1]) as f32)).collect();
            let last = abs.len() - 1;
            let was = abs.clone();
            let mut moved = false;
            for (key, idx, start) in [("startBinding", 0usize, true), ("endBinding", last, false)] {
                let Some((sid, fp)) = binding_of(e, key) else { continue };
                match shapes.get(&sid) {
                    Some((_, r)) => {
                        if let Some(p) = self.follow.place((&e.id, start), &sid, fp, *r, abs[idx]).filter(|p| (abs[idx] - *p).length() > 0.01) {
                            abs[idx] = p;
                            moved = true;
                        }
                    }
                    // the shape was removed: the end stays where it is, unattached. A binding to what was never there to follow
                    // (a missing element, a picture, a frame) is left as the file has it.
                    None => {
                        if !unshown.contains(&sid) && self.follow.gone((&e.id, start), &sid) {
                            e.extra.insert(key.into(), Value::Null);
                            (moved, freed) = (true, true);
                        }
                    }
                }
            }
            // both ends went the same way: the bends go along (DRAW-067); an elbow arrow finds its own way
            if !elbow::is_elbow(e) {
                carry_bends(&was, &mut abs);
            }
            if moved && abs.iter().all(|p| p.is_finite()) {
                any |= elbow::set_path(e, &abs);
            }
        }
        // a binding that was emptied is a change, also where the arrow itself stayed
        any || freed
    }

    /// After shapes moved: a connection that now runs through one of its own shapes switches to
    /// the pair of anchors that face each other. Connections that still look fine keep the
    /// anchors the person picked.
    pub(super) fn tidy_connections(&mut self, moved: &[String]) {
        let shapes: HashMap<String, (String, Rect)> = self.scene.shown().filter(|e| is_bindable(e)).map(|e| (e.id.clone(), (e.kind.clone(), e.bounds()))).collect();
        let mut fixes: Vec<BindingFix> = Vec::new();
        for e in self.scene.shown().filter(|e| e.is_linear() && e.points.len() == 2 && !elbow::is_elbow(e)) {
            let (Some(a), Some(b)) = (binding_of(e, "startBinding"), binding_of(e, "endBinding")) else { continue };
            if !moved.contains(&a.0) && !moved.contains(&b.0) {
                continue;
            }
            let at = |i: usize| Pos2::new((e.x + e.points[i][0]) as f32, (e.y + e.points[i][1]) as f32);
            let (Some(one), Some(two)) = (self.tidy_end(&shapes, &a, at(0)), self.tidy_end(&shapes, &b, at(1))) else { continue };
            let [start, last] = rules::tidy(&one, &two);
            fixes.extend(start.map(|ratio| (e.id.clone(), true, a.0.clone(), ratio)));
            fixes.extend(last.map(|ratio| (e.id.clone(), false, b.0.clone(), ratio)));
        }
        for (line, start, shape, ratio) in fixes {
            self.set_binding(&line, start, Some((shape, ratio)));
        }
        self.update_bindings();
    }

    /// One end of a connection to be tidied, as [`rules::tidy_end`] sees it; none also for an end at a shape that is not there.
    fn tidy_end<'a>(&self, shapes: &'a HashMap<String, (String, Rect)>, (id, fixed): &(String, Option<[f32; 2]>), end: Pos2) -> Option<TidyEnd<'a>> {
        let (kind, rect) = shapes.get(id)?;
        rules::tidy_end(kind, *rect, self.devices().ports.get(id).copied(), *fixed, end)
    }

    /// When lines are dragged on their own, their ends let go of shapes that stay put.
    pub(super) fn detach_unselected(&mut self) {
        let sel = self.moving();
        let lines: Vec<(String, Option<String>, Option<String>)> =
            self.scene.live().filter(|e| sel.contains(&e.id) && e.is_linear()).map(|e| (e.id.clone(), binding_of(e, "startBinding").map(|b| b.0), binding_of(e, "endBinding").map(|b| b.0))).collect();
        for (id, s, en) in lines {
            if s.map(|s| !sel.contains(&s)).unwrap_or(false) {
                self.set_binding(&id, true, None);
            }
            if en.map(|s| !sel.contains(&s)).unwrap_or(false) {
                self.set_binding(&id, false, None);
            }
        }
    }

    /// The boxes of the shapes, texts and pictures that a move of `ids` takes along, and of all others (DRAW-059).
    pub(super) fn shape_boxes(&self, ids: &[String]) -> (Vec<Rect>, Vec<Rect>) {
        let moving: HashSet<String> = self.split_fixed(ids).0.into_iter().collect();
        let shapes = self.scene.shown().filter(|e| is_bindable(e) || e.kind == "image");
        let (moved, others): (Vec<&Element>, Vec<&Element>) = shapes.partition(|e| moving.contains(&e.id));
        (moved.iter().map(|e| e.bounds()).collect(), others.iter().map(|e| e.bounds()).collect())
    }

    /// The cables that a move of `ids` pulls at (DRAW-059).
    pub(super) fn cables_out(&self, ids: &[String]) -> Vec<(String, Cable)> {
        let moving: HashSet<String> = self.split_fixed(ids).0.into_iter().collect();
        let on = |e: &Element, key: &str| binding_of(e, key).is_some_and(|b| moving.contains(&b.0));
        let cables = self.scene.shown().filter(|e| is_connector(e) && e.points.len() >= 2 && !elbow::is_elbow(e) && !moving.contains(&e.id));
        let leaving = |e: &Element| {
            let (start, end) = (on(e, "startBinding"), on(e, "endBinding"));
            let n = e.points.len();
            let at = |i: usize| Pos2::new((e.x + e.points[i][0]) as f32, (e.y + e.points[i][1]) as f32);
            let (near, next) = if start { (0, 1) } else { (n - 1, n - 2) };
            (start != end).then(|| (e.id.clone(), Cable { end: at(near), other: at(next) }))
        };
        cables.filter_map(leaving).collect()
    }

    /// The shape that "Straighten connection" moves for this cable (DRAW-059).
    pub(super) fn cable_shape(&self, id: &str) -> Result<String, String> {
        let e = self.scene.shown().find(|e| e.id == id && is_connector(e));
        if e.is_some_and(elbow::is_elbow) {
            return Err(tr("draw-straight-elbow"));
        }
        let there = |key: &str| {
            let shape = binding_of(e?, key)?.0;
            self.scene.shown().any(|s| s.id == shape && is_bindable(s)).then_some(shape)
        };
        there("endBinding").or_else(|| there("startBinding")).ok_or_else(|| tr("draw-straight-loose"))
    }

    // ------------------------------------------------------------------ style panel

    pub(super) fn apply_changes(&mut self, changes: Vec<Change>) {
        if self.ed.selection.is_empty() {
            return;
        }
        self.snapshot();
        let sel = self.ed.selection.clone();
        // text changes go to text elements, and to the labels of selected shapes
        let mut text_targets: Vec<String> = sel.clone();
        for id in &sel {
            if let Some(l) = self.label_of(id) {
                text_targets.push(l);
            }
        }
        for e in self.scene.elements.iter_mut().filter(|e| !e.is_deleted) {
            let is_sel = sel.contains(&e.id);
            let is_text_target = e.kind == "text" && text_targets.contains(&e.id);
            if !is_sel && !is_text_target {
                continue;
            }
            for c in &changes {
                match c {
                    Change::Stroke(v) if is_sel && e.kind != "text" => e.stroke_color = v.clone(),
                    Change::Bg(v) if is_sel && is_shape(e) => e.background_color = v.clone(),
                    Change::Fill(v) if is_sel && is_shape(e) => e.fill_style = v.clone(),
                    Change::Width(v) if is_sel && e.kind != "text" => e.stroke_width = *v,
                    Change::StrokeStyle(v) if is_sel && e.kind != "text" => e.stroke_style = v.clone(),
                    Change::Rough(v) if is_sel && e.kind != "text" => e.roughness = *v,
                    Change::Opacity(v) => e.opacity = *v,
                    Change::Round(v) if is_sel && matches!(e.kind.as_str(), "rectangle" | "diamond") => {
                        e.extra.insert("roundness".into(), if *v { json!({"type": 3}) } else { Value::Null });
                    }
                    Change::Font(v) if is_text_target => {
                        e.extra.insert("fontFamily".into(), json!(v));
                    }
                    Change::FontSize(v) if is_text_target => e.font_size = Some(*v),
                    Change::TextColor(v) if is_text_target => e.stroke_color = v.clone(),
                    Change::LabelBg(v) if is_text_target => e.background_color = v.clone(),
                    Change::Align(v) if is_text_target => {
                        e.extra.insert("textAlign".into(), json!(v));
                    }
                    Change::StartHead(v) if is_sel && e.is_linear() => {
                        e.extra.insert("startArrowhead".into(), v.clone().map(Value::from).unwrap_or(Value::Null));
                    }
                    Change::EndHead(v) if is_sel && e.is_linear() => {
                        e.extra.insert("endArrowhead".into(), v.clone().map(Value::from).unwrap_or(Value::Null));
                    }
                    _ => {}
                }
            }
        }
        // free text: keep its size in step with font changes
        let ids: Vec<String> = text_targets;
        self.touch_ids(&ids);
        self.changed();
        self.remeasure_free_text = true;
    }
}

/// The binding of an end after Shale bound or freed it. Of a binding to the same element, keys Shale does not set stay.
fn binding_value(old: Option<&Value>, target: Option<&(String, [f32; 2])>) -> Value {
    let Some((sid, fp)) = target else { return Value::Null };
    let mut map = old.and_then(Value::as_object).filter(|o| o.get("elementId").and_then(Value::as_str) == Some(sid)).cloned().unwrap_or_default();
    map.insert("elementId".into(), json!(sid));
    map.insert("focus".into(), json!(0.0));
    map.insert("gap".into(), json!(0.0));
    map.insert("fixedPoint".into(), json!([fp[0], fp[1]]));
    Value::Object(map)
}

fn push_bound(shape: &mut Element, id: &str, kind: &str) {
    let mut list = shape.extra.get("boundElements").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    if !list.iter().any(|b| b.get("id").and_then(|v| v.as_str()) == Some(id)) {
        list.push(json!({"id": id, "type": kind}));
    }
    shape.extra.insert("boundElements".into(), Value::Array(list));
}

/// Takes `id` out of the shape's `boundElements`; whether it was there. A list that does not name it is left as it is.
fn remove_bound(shape: &mut Element, id: &str) -> bool {
    let Some(list) = shape.extra.get("boundElements").and_then(|v| v.as_array()) else { return false };
    let named = |b: &Value| b.get("id").and_then(|v| v.as_str()) == Some(id);
    if !list.iter().any(named) {
        return false;
    }
    let list: Vec<Value> = list.iter().filter(|b| !named(b)).cloned().collect();
    shape.extra.insert("boundElements".into(), if list.is_empty() { Value::Null } else { Value::Array(list) });
    true
}

/// Set a line's points from absolute positions (the first point becomes x, y).
pub fn set_abs_points(e: &mut Element, abs: &[Pos2]) {
    if abs.is_empty() {
        return;
    }
    let o = abs[0];
    e.x = o.x as f64;
    e.y = o.y as f64;
    e.points = abs.iter().map(|p| [(p.x - o.x) as f64, (p.y - o.y) as f64]).collect();
    let b = e.points_box();
    e.width = b.width() as f64;
    e.height = b.height() as f64;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc_with_two_boxes() -> (DrawingDoc, String, String, String) {
        let mut d = DrawingDoc::new(PathBuf::from("t.excalidraw"), "");
        let mut a = d.new_element("rectangle", Pos2::new(0.0, 0.0));
        a.width = 100.0;
        a.height = 60.0;
        let mut b = d.new_element("rectangle", Pos2::new(300.0, 0.0));
        b.width = 100.0;
        b.height = 60.0;
        let line = d.new_element("arrow", Pos2::new(100.0, 30.0));
        let (ia, ib, il) = (a.id.clone(), b.id.clone(), line.id.clone());
        d.scene.elements.extend([a, b, line]);
        (d, ia, ib, il)
    }

    // spec: DRAW-003
    #[test]
    fn snapping_finds_edge_middles() {
        let (d, a, _, _) = doc_with_two_boxes();
        let (id, ratio, p) = d.find_snap(Pos2::new(103.0, 33.0), None).unwrap();
        assert_eq!(id, a);
        assert_eq!(ratio, [1.0, 0.5]);
        assert_eq!(p, Pos2::new(100.0, 30.0));
        assert!(d.find_snap(Pos2::new(200.0, 200.0), None).is_none());
    }

    // spec: DRAW-003
    #[test]
    fn connections_follow_moved_shapes() {
        let (mut d, a, b, l) = doc_with_two_boxes();
        d.set_binding(&l, true, Some((a.clone(), [1.0, 0.5])));
        d.set_binding(&l, false, Some((b.clone(), [0.0, 0.5])));
        d.update_bindings();
        let line = d.scene.elements.iter().find(|e| e.id == l).unwrap().clone();
        assert_eq!((line.x, line.y), (100.0, 30.0));
        assert_eq!(line.points.last().unwrap(), &[200.0, 0.0]);
        // shapes know about the connection (Excalidraw boundElements)
        let sa = d.scene.elements.iter().find(|e| e.id == a).unwrap();
        assert!(sa.extra["boundElements"].as_array().unwrap().iter().any(|v| v["id"] == l.as_str()));
        // move shape b down: the end follows
        d.scene.elements.iter_mut().find(|e| e.id == b).unwrap().y += 100.0;
        assert!(d.update_bindings());
        let line = d.scene.elements.iter().find(|e| e.id == l).unwrap();
        let end = Pos2::new((line.x + line.points[1][0]) as f32, (line.y + line.points[1][1]) as f32);
        assert_eq!(end, Pos2::new(300.0, 130.0));
        // deleting a shape lets go of the line
        d.scene.elements.iter_mut().find(|e| e.id == a).unwrap().is_deleted = true;
        d.update_bindings();
        let line = d.scene.elements.iter().find(|e| e.id == l).unwrap();
        assert!(line.extra["startBinding"].is_null());
        // saved file keeps the Excalidraw binding fields
        let json = d.scene.to_json();
        assert!(json.contains("\"endBinding\"") && json.contains("\"fixedPoint\""));
    }

    // spec: DRAW-003
    #[test]
    fn labels_are_centred_and_follow() {
        let (mut d, a, _, _) = doc_with_two_boxes();
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
        d.edit_label(&a);
        d.ed.text_buf = "Hello".into();
        let id = d.ed.editing_text.clone().unwrap();
        if let Some(t) = d.scene.elements.iter_mut().find(|e| e.id == id) {
            t.text = Some("Hello".into());
        }
        d.ed.editing_text = None;
        d.sync_labels(&ctx);
        let t = d.scene.elements.iter().find(|e| e.id == id).unwrap().clone();
        assert_eq!(container_of(&t).as_deref(), Some(a.as_str()));
        assert!(((t.x + t.width / 2.0) - 50.0).abs() < 0.5, "label centred horizontally");
        assert!(((t.y + t.height / 2.0) - 30.0).abs() < 0.5, "label centred vertically");
        d.scene.elements.iter_mut().find(|e| e.id == a).unwrap().x += 40.0;
        d.sync_labels(&ctx);
        let t2 = d.scene.elements.iter().find(|e| e.id == id).unwrap();
        assert!((t2.x - t.x - 40.0).abs() < 0.01);
        // removing the shape removes its label
        d.scene.elements.iter_mut().find(|e| e.id == a).unwrap().is_deleted = true;
        d.sync_labels(&ctx);
        assert!(d.scene.elements.iter().find(|e| e.id == id).unwrap().is_deleted);
    }

    fn font_ctx() -> egui::Context {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
        ctx
    }

    /// The two boxes with a bent line or arrow (200 right, 100 down: its middle is at (250, 30))
    /// and a label "flows" on it.
    fn doc_with_a_labelled_path(kind: &str) -> (DrawingDoc, String, String) {
        let (mut d, _, _, l) = doc_with_two_boxes();
        let path = d.scene.elements.iter_mut().find(|e| e.id == l).unwrap();
        path.kind = kind.into();
        set_abs_points(path, &[Pos2::new(100.0, 30.0), Pos2::new(300.0, 30.0), Pos2::new(300.0, 130.0)]);
        d.edit_label(&l);
        let id = d.ed.editing_text.take().unwrap();
        d.ed.text_buf.clear();
        d.scene.elements.iter_mut().find(|e| e.id == id).unwrap().text = Some("flows".into());
        (d, l, id)
    }

    fn centre_of(d: &DrawingDoc, id: &str) -> Pos2 {
        d.scene.elements.iter().find(|e| e.id == id).unwrap().bounds().center()
    }

    // spec: DRAW-021
    #[test]
    fn a_line_or_arrow_label_sits_on_the_middle_of_the_path_and_follows_it() {
        let ctx = font_ctx();
        for kind in ["arrow", "line"] {
            let (mut d, l, id) = doc_with_a_labelled_path(kind);
            // with sharp edges; the curve is below
            d.scene.elements.iter_mut().find(|e| e.id == l).unwrap().extra.insert("roundness".into(), Value::Null);
            let t = d.scene.elements.iter().find(|e| e.id == id).unwrap();
            assert_eq!(container_of(t).as_deref(), Some(l.as_str()), "{kind}");
            let path = d.scene.elements.iter().find(|e| e.id == l).unwrap();
            assert!(path.extra["boundElements"].as_array().unwrap().iter().any(|b| b["id"] == id.as_str() && b["type"] == "text"), "{kind}");
            d.sync_labels(&ctx);
            let c = centre_of(&d, &id);
            assert!((c - Pos2::new(250.0, 30.0)).length() < 0.5, "{kind} centred on the middle of the path: {c:?}");
            // the path moves: the label goes along
            d.scene.elements.iter_mut().find(|e| e.id == l).unwrap().y += 50.0;
            d.sync_labels(&ctx);
            let c = centre_of(&d, &id);
            assert!((c - Pos2::new(250.0, 80.0)).length() < 0.5, "{kind} {c:?}");
            // turned half round its box (centre (200, 130)), the middle of the path is at (150, 180)
            d.scene.elements.iter_mut().find(|e| e.id == l).unwrap().angle = std::f64::consts::PI;
            d.sync_labels(&ctx);
            let c = centre_of(&d, &id);
            assert!((c - Pos2::new(150.0, 180.0)).length() < 0.5, "{kind} {c:?}");
            // the path is deleted: so is its label
            d.scene.elements.iter_mut().find(|e| e.id == l).unwrap().is_deleted = true;
            d.sync_labels(&ctx);
            assert!(d.scene.elements.iter().find(|e| e.id == id).unwrap().is_deleted, "{kind}");
        }
        // a scribble takes no label: a label on one is removed
        let (mut d, l, id) = doc_with_a_labelled_path("line");
        d.scene.elements.iter_mut().find(|e| e.id == l).unwrap().kind = "freedraw".into();
        d.sync_labels(&ctx);
        assert!(d.scene.elements.iter().find(|e| e.id == id).unwrap().is_deleted);
    }

    // spec: DRAW-065
    #[test]
    fn draw_065_the_box_of_a_curve_holds_its_bow_and_the_file_keeps_the_box_of_its_points() {
        let mut d = DrawingDoc::new(PathBuf::from("t.excalidraw"), "");
        let mut e = d.new_element("line", Pos2::new(0.0, 0.0));
        e.extra.insert("roundness".into(), serde_json::json!({"type": 2}));
        set_abs_points(&mut e, &[Pos2::new(0.0, 0.0), Pos2::new(100.0, 0.0), Pos2::new(100.0, 100.0), Pos2::new(0.0, 100.0)]);
        // the middle bend bows past x = 100
        assert!(e.bounds().max.x > 110.0, "{:?}", e.bounds());
        assert_eq!((e.width, e.height), (100.0, 100.0));
        assert_eq!(e.points_box().max, Pos2::new(100.0, 100.0));
        let held = e.bounds().expand(0.01);
        assert!(crate::drawing::linear_points(&e).into_iter().all(|p| held.contains(p)));
        d.scene.elements.push(e);
        assert!(d.scene.bounds().unwrap().max.x > 110.0);
    }

    // spec: DRAW-065
    #[test]
    fn draw_065_a_curved_line_is_hit_and_labelled_on_its_curve() {
        let ctx = font_ctx();
        let (mut d, l, id) = doc_with_a_labelled_path("arrow");
        d.sync_labels(&ctx);
        assert!((centre_of(&d, &id) - Pos2::new(300.0, 30.0)).length() < 0.5, "on the middle point: {:?}", centre_of(&d, &id));
        let line = d.scene.elements.iter().find(|e| e.id == l).unwrap().clone();
        // half way along the first piece the curve lies 6.25 above the straight line between its ends: its control points are
        // (133.3, 30) and (266.7, 13.3), a sixth of the line from the point before to the point after
        let (on_curve, on_chord) = (Pos2::new(200.0, 23.75), Pos2::new(200.0, 30.0));
        assert!(hit(&line, on_curve, 3.0));
        assert!(!hit(&line, on_chord, 3.0));
        assert!(d.scene.bounds().unwrap().max.x > 305.0, "the curve counts for the size of the drawing");
        let mut sharp = line;
        sharp.extra.insert("roundness".into(), Value::Null);
        assert!(hit(&sharp, on_chord, 3.0) && !hit(&sharp, on_curve, 3.0));
    }

    // spec: DRAW-021, DRAW-003
    #[test]
    fn a_line_label_follows_when_an_attached_shape_moves() {
        let (mut d, a, b, l) = doc_with_two_boxes();
        let ctx = font_ctx();
        d.scene.elements.iter_mut().find(|e| e.id == l).unwrap().kind = "line".into();
        d.set_binding(&l, true, Some((a, [1.0, 0.5])));
        d.set_binding(&l, false, Some((b.clone(), [0.0, 0.5])));
        d.update_bindings();
        d.edit_label(&l);
        let id = d.ed.editing_text.take().unwrap();
        d.scene.elements.iter_mut().find(|e| e.id == id).unwrap().text = Some("flows".into());
        d.sync_labels(&ctx);
        let c = centre_of(&d, &id);
        assert!((c - Pos2::new(200.0, 30.0)).length() < 0.5, "{c:?}");
        // box b moves 100 down: the line's end goes to (300, 130), its middle to (200, 80)
        d.scene.elements.iter_mut().find(|e| e.id == b).unwrap().y += 100.0;
        assert!(d.update_bindings());
        d.sync_labels(&ctx);
        let c = centre_of(&d, &id);
        assert!((c - Pos2::new(200.0, 80.0)).length() < 0.5, "{c:?}");
    }

    // spec: DRAW-021
    #[test]
    fn a_closed_line_is_labelled_in_the_middle_of_its_box() {
        let (mut d, l, id) = doc_with_a_labelled_path("line");
        let ctx = font_ctx();
        let p = Pos2::new;
        let line = d.scene.elements.iter_mut().find(|e| e.id == l).unwrap();
        set_abs_points(line, &[p(0.0, 200.0), p(100.0, 200.0), p(100.0, 300.0), p(0.0, 300.0), p(0.0, 200.0)]);
        assert!(is_closed_line(line));
        d.sync_labels(&ctx);
        let c = centre_of(&d, &id);
        assert!((c - p(50.0, 250.0)).length() < 0.5, "{c:?}");
    }

    // spec: DRAW-021, DRAW-009
    #[test]
    fn a_line_or_arrow_label_is_saved_and_loaded_as_bound_and_syncing_changes_nothing() {
        let ctx = font_ctx();
        for kind in ["arrow", "line"] {
            let (d, l, id) = doc_with_a_labelled_path(kind);
            let json = d.scene.to_json();
            let mut back = DrawingDoc::new(PathBuf::from("t.excalidraw"), &json);
            back.sync_labels(&ctx);
            assert!(!back.dirty, "{kind}: opening marks nothing as changed");
            let t = back.scene.elements.iter().find(|e| e.id == id).unwrap();
            assert!(!t.is_deleted, "{kind}: the label is kept when the file is loaded");
            assert_eq!(container_of(t).as_deref(), Some(l.as_str()), "{kind}");
            let path = back.scene.elements.iter().find(|e| e.id == l).unwrap();
            assert!(path.extra["boundElements"].as_array().unwrap().iter().any(|b| b["id"] == id.as_str()), "{kind}");
            let c = centre_of(&back, &id);
            // a curve of three points: on the middle one
            assert!((c - Pos2::new(300.0, 30.0)).length() < 0.5, "{kind} {c:?}");
        }
    }

    // spec: DRAW-021
    #[test]
    fn a_duplicated_line_or_arrow_gets_its_own_bound_label() {
        for kind in ["arrow", "line"] {
            let (mut d, l, id) = doc_with_a_labelled_path(kind);
            d.ed.selection = vec![l.clone()];
            d.duplicate_selection();
            let copy = d.ed.selection[0].clone();
            assert_ne!(copy, l, "{kind}");
            let copy_label = d.label_of(&copy).expect("the copy has a label");
            assert_ne!(copy_label, id, "{kind}");
            let t = d.scene.elements.iter().find(|e| e.id == copy_label).unwrap();
            assert_eq!(t.text.as_deref(), Some("flows"), "{kind}");
            let path = d.scene.elements.iter().find(|e| e.id == copy).unwrap();
            assert!(path.extra["boundElements"].as_array().unwrap().iter().any(|b| b["id"] == copy_label.as_str()), "{kind}");
            assert_eq!(d.label_of(&l).as_deref(), Some(id.as_str()), "{kind}: the original keeps its label");
        }
    }

    // spec: DRAW-021
    #[test]
    fn duplicating_a_selection_with_the_bound_label_gives_each_shape_one_label() {
        for kind in ["arrow", "line"] {
            let (mut d, l, id) = doc_with_a_labelled_path(kind);
            // select all takes the label text along with its container
            d.ed.selection = vec![l.clone(), id.clone()];
            d.duplicate_selection();
            let live_labels = d.scene.live().filter(|e| e.kind == "text").count();
            assert_eq!(live_labels, 2, "{kind}: one label for the original and one for the copy");
            assert_eq!(d.label_of(&l).as_deref(), Some(id.as_str()), "{kind}: the original keeps its label");
            assert_eq!(d.ed.selection.len(), 1, "{kind}: the label is not selected on its own");
            let copy = d.ed.selection[0].clone();
            let path = d.scene.elements.iter().find(|e| e.id == copy).unwrap();
            assert_eq!(path.extra["boundElements"].as_array().unwrap().len(), 1, "{kind}: the copy has one bound label");
            let orig = d.scene.elements.iter().find(|e| e.id == l).unwrap();
            assert_eq!(orig.extra["boundElements"].as_array().unwrap().len(), 1, "{kind}: the original has one bound label");
        }
    }

    // spec: DRAW-004
    #[test]
    fn arrange_and_spread_move_shapes_and_keep_connections() {
        let (mut d, a, b, l) = doc_with_two_boxes();
        d.set_binding(&l, true, Some((a.clone(), [1.0, 0.5])));
        d.set_binding(&l, false, Some((b.clone(), [0.0, 0.5])));
        d.update_bindings();
        d.spread_shapes(1.25);
        let ra = d.scene.elements.iter().find(|e| e.id == a).unwrap().bounds();
        let rb = d.scene.elements.iter().find(|e| e.id == b).unwrap().bounds();
        assert!(rb.center().x - ra.center().x > 360.0);
        let line = d.scene.elements.iter().find(|e| e.id == l).unwrap();
        let end = Pos2::new((line.x + line.points[1][0]) as f32, (line.y + line.points[1][1]) as f32);
        assert!((end - Pos2::new(rb.min.x, rb.center().y)).length() < 0.5, "connection end stays on the shape");
        d.auto_arrange();
        assert!(d.ed.layout_msg.as_deref().unwrap_or("").starts_with("Arranged"));
        // undo brings the old positions back
        d.undo();
        d.undo();
        let ra2 = d.scene.elements.iter().find(|e| e.id == a).unwrap().bounds();
        assert_eq!(ra2.min, Pos2::new(0.0, 0.0));
    }

    // spec: DRAW-004
    #[test]
    fn when_a_step_cannot_be_taken_nothing_moves_there_is_no_undo_step_and_a_message_says_why() {
        let positions = |d: &DrawingDoc| d.scene.elements.iter().map(|e| (e.x, e.y)).collect::<Vec<_>>();
        // one shape: nothing to arrange or spread
        let mut d = DrawingDoc::new(PathBuf::from("t.excalidraw"), "");
        let one = d.new_element("rectangle", Pos2::new(5.0, 5.0));
        d.scene.elements.push(one);
        let before = positions(&d);
        d.auto_arrange();
        assert_eq!(d.ed.layout_msg.as_deref(), Some("Nothing to arrange: add at least two shapes"));
        d.spread_shapes(1.25);
        assert_eq!(d.ed.layout_msg.as_deref(), Some("Select at least two shapes"));
        assert!(positions(&d) == before && !d.history.can_undo() && !d.dirty, "nothing moved, nothing to undo");
        // two shapes at the least distance they may have: pulling them together is refused
        let mut d = DrawingDoc::new(PathBuf::from("t.excalidraw"), "");
        for x in [0.0, 116.5] {
            let mut e = d.new_element("rectangle", Pos2::new(x, 0.0));
            e.width = 100.0;
            e.height = 60.0;
            d.scene.elements.push(e);
        }
        let before = positions(&d);
        d.spread_shapes(0.8);
        assert_eq!(d.ed.layout_msg.as_deref(), Some("Shapes are as close as they can be without overlapping"));
        assert!(positions(&d) == before && !d.history.can_undo() && !d.dirty, "nothing moved, nothing to undo");
    }

    // spec: DRAW-003
    #[test]
    fn line_endings_and_patterns_are_saved() {
        let (mut d, _, _, l) = doc_with_two_boxes();
        d.ed.selection = vec![l.clone()];
        d.apply_changes(vec![Change::StartHead(Some("diamond".into())), Change::EndHead(Some("triangle".into())), Change::StrokeStyle("dashdot".into())]);
        let e = d.scene.elements.iter().find(|e| e.id == l).unwrap();
        assert_eq!(e.extra["startArrowhead"], "diamond");
        assert_eq!(e.extra["endArrowhead"], "triangle");
        assert_eq!(e.stroke_style, "dashdot");
        d.apply_changes(vec![Change::EndHead(None)]);
        assert!(d.scene.elements.iter().find(|e| e.id == l).unwrap().extra["endArrowhead"].is_null());
    }
}
