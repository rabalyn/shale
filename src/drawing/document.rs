//! The open Excalidraw drawing as the editor sees it (DRAW-029): what is on screen, asked of the scene, and the editor's
//! requests, done in the scene at once. (A child module of `drawing`.)

use super::*;
use crate::diagram_canvas::points::{LinePoints, PointEdit};
use crate::diagram_canvas::{Keep, HAND_REACH, REACH};
use crate::draw_editor::{CableEnd, Document, Highlight, LineColouring, Outline, PanelState, Plain, RingItem, Snap, Start, TextBox};
use crate::shapes::board::{Board, Handle};
use crate::shapes::board_file::{Ask, BoardFile, Measure, Refused, Step};
use crate::shapes::label::Label;
use std::rc::Rc;

/// The board of one state of a drawing, with where each device's parts are.
pub(super) struct Known {
    pub(super) board: Rc<Board>,
    /// for each device of the page, in its order
    pub(super) parts: Vec<board::Parts>,
}

impl DrawingDoc {
    /// The board as the scene holds it now; every reader takes it from here, so a state is read once.
    pub(super) fn reading(&self) -> &Known {
        self.reading.get_or_init(|| {
            #[cfg(test)]
            self.reads.set(self.reads.get() + 1);
            let mut read = board::read_board(&self.scene);
            read.board.stamp = self.revision;
            Known { board: Rc::new(read.board), parts: read.parts }
        })
    }
}

/// The Excalidraw element kind a shape or line tool makes.
fn element_kind(tool: Tool) -> &'static str {
    match tool {
        Tool::Rectangle => "rectangle",
        Tool::Diamond => "diamond",
        Tool::Ellipse => "ellipse",
        Tool::Arrow => "arrow",
        Tool::Line => "line",
        Tool::Text => "text",
        _ => "freedraw",
    }
}

fn is_path_end_kind(e: &Element) -> bool {
    matches!(e.kind.as_str(), "line" | "arrow")
}

impl DrawingDoc {
    fn element_mut(&mut self, id: &str) -> Option<&mut Element> {
        self.scene.elements.iter_mut().find(|e| e.id == id)
    }

    fn live_element(&self, id: &str) -> Option<&Element> {
        self.scene.shown().find(|e| e.id == id)
    }

    /// The top free or bound text at `at`.
    fn text_at(&self, at: Pos2, tol: f32) -> Option<String> {
        let live: Vec<&Element> = self.scene.shown().collect();
        live.iter().rev().find(|e| e.kind == "text" && hit(e, at, tol)).map(|e| e.id.clone())
    }

    /// Scale the points of a resized scribble from its box `ob` to `nr`, mirrored when dragged past the anchor.
    fn scaled_points(orig: &Element, nr: Rect, anchor: Pos2, to: Pos2) -> Vec<[f64; 2]> {
        let ob = orig.bounds();
        let sx = if ob.width() > 0.5 { nr.width() / ob.width() } else { 1.0 };
        let sy = if ob.height() > 0.5 { nr.height() / ob.height() } else { 1.0 };
        let flip_x = (to.x < anchor.x) == ((anchor.x - ob.min.x).abs() < 0.01);
        let flip_y = (to.y < anchor.y) == ((anchor.y - ob.min.y).abs() < 0.01);
        orig.points
            .iter()
            .map(|p| {
                let ax = orig.x + p[0] - ob.min.x as f64;
                let ay = orig.y + p[1] - ob.min.y as f64;
                let mut nx = ax * sx as f64;
                let mut ny = ay * sy as f64;
                if flip_x {
                    nx = nr.width() as f64 - nx;
                }
                if flip_y {
                    ny = nr.height() as f64 - ny;
                }
                [nx, ny]
            })
            .collect()
    }
}

impl Document for DrawingDoc {
    type Action = DrawingAction;

    fn maker_marks(&self) -> Vec<crate::shapes::makers::Mark> {
        super::board::maker_marks(&self.scene)
    }

    fn editor(&self) -> &Editor {
        &self.ed
    }

    fn editor_mut(&mut self) -> &mut Editor {
        &mut self.ed
    }

    fn content_bounds(&self) -> Option<Rect> {
        self.scene.bounds()
    }

    fn paint(&mut self, ui: &mut Ui, view: &View, dark: bool, resp: &egui::Response, painter: &egui::Painter, vault: &crate::vault::Vault) -> bool {
        // keep labels centred and connections attached; the first pass after opening only tidies
        // the scene in memory, so looking at a drawing never rewrites its file
        if self.sync_labels(ui.ctx()) {
            self.scene_written();
        }
        match (self.update_bindings(), self.settled) {
            (true, true) => self.lines_changed(),
            (true, false) => self.scene_written(),
            (false, _) => {}
        }
        self.settled = true;
        if self.remeasure_free_text {
            self.remeasure_free_text = false;
            let ctx = ui.ctx().clone();
            let mut resized = false;
            for e in self.scene.elements.iter_mut().filter(|e| !e.is_deleted && e.in_reach() && e.kind == "text" && container_of(e).is_none()) {
                let sz = ctx.fonts_mut(|f| f.layout_job(text_job(e, 1.0, Color32::WHITE, None))).size();
                resized |= (e.width, e.height) != (sz.x as f64, sz.y as f64);
                e.width = sz.x as f64;
                e.height = sz.y as f64;
            }
            if resized {
                self.scene_written();
            }
        }
        self.refresh_cable_colours();
        let pics = crate::drawing::pictures::textures(ui.ctx(), &self.scene, vault, &self.rel);
        self.refresh_far(ui.ctx(), view, painter.clip_rect());
        paint_seen(painter, &self.scene, view, dark, self.ed.editing_text.as_deref(), &pics, self.far.seen());
        self.paint_links(ui, painter, view, resp, vault)
    }

    fn follow(&mut self, ui: &Ui, view: &View, at: Pos2, tol: f32) -> Option<DrawingAction> {
        self.follow_click(ui, view, at, tol)
    }

    fn link_action(&self, at: Option<Pos2>) -> Option<DrawingAction> {
        self.link_of(at)
    }

    fn box_action(action: crate::editor::EditorAction) -> DrawingAction {
        DrawingAction::Editor(action)
    }

    fn hit(&self, at: Pos2, tol: f32) -> Option<String> {
        self.topmost_hit(at, tol)
    }

    fn selected_boxes(&self) -> Vec<Rect> {
        self.scene.shown().filter(|e| self.ed.selection.contains(&e.id)).map(|e| e.bounds()).collect()
    }

    fn selection_bounds(&self) -> Option<Rect> {
        DrawingDoc::selection_bounds(self)
    }

    fn line_colouring(&self) -> LineColouring {
        self.cable_colouring()
    }

    fn set_line_colouring(&mut self, to: LineColouring) {
        self.set_cable_colouring(to);
    }

    fn toggle_coloured_lines(&mut self) {
        self.toggle_cable_colours();
    }

    fn line_legend(&self, dark: bool) -> Vec<(Color32, String)> {
        self.cable_legend(dark)
    }

    fn signal_tints(&self) -> bool {
        self.far.tints()
    }

    fn toggle_signal_tints(&mut self) {
        self.far.toggle_tints();
    }

    fn highlight(&self) -> Highlight {
        self.highlight_of_selection()
    }

    fn outlines(&self, ids: &[String]) -> std::collections::HashMap<String, Outline> {
        self.outlines_of(ids)
    }

    fn paint_over(&self, ids: &[String], painter: &egui::Painter, view: &View, dark: bool) {
        self.paint_above(ids, painter, view, dark);
    }

    fn is_line(&self, id: &str) -> bool {
        self.live_element(id).is_some_and(is_path_end_kind)
    }

    fn line_points(&self, id: &str) -> Option<LinePoints> {
        self.points_of(id)
    }

    fn edit_point(&mut self, id: &str, edit: PointEdit) -> bool {
        self.change_point(id, edit)
    }

    fn finish_points(&mut self, id: &str) {
        self.close_point_step(id);
    }

    fn why_no_bends(&self) -> Option<String> {
        self.no_bends_reason()
    }

    fn remove_bends(&mut self) {
        self.straighten_bends();
    }

    fn line_ends(&self, id: &str) -> Option<[(Pos2, bool); 2]> {
        let l = self.live_element(id).filter(|e| is_path_end_kind(e) && e.points.len() >= 2)?;
        // the line of a heading is a part of its device (DRAW-055)
        if !self.split_fixed(std::slice::from_ref(&l.id)).1.is_empty() {
            return None;
        }
        let at = turned_points(l);
        let end = |p: Pos2, field: &str| (p, binding_of(l, field).is_some());
        Some([end(at[0], "startBinding"), end(*at.last()?, "endBinding")])
    }

    fn is_scribble(&self, id: &str) -> bool {
        self.live_element(id).is_some_and(|e| e.kind == "freedraw")
    }

    fn snap(&self, at: Pos2, skip: Option<&str>) -> Option<Snap> {
        self.find_snap(at, skip)
    }

    fn attached_to(&self, id: &str, start: bool) -> Option<String> {
        let e = self.scene.elements.iter().find(|e| e.id == id)?;
        binding_of(e, if start { "startBinding" } else { "endBinding" }).map(|b| b.0)
    }

    fn end_neighbour(&self, id: &str, start: bool) -> Option<Pos2> {
        let e = self.scene.elements.iter().find(|e| e.id == id)?;
        let n = e.points.len();
        let p = if start { e.points.get(1).or(e.points.first()) } else { e.points.get(n.saturating_sub(2)) }?;
        Some(Pos2::new((e.x + p[0]) as f32, (e.y + p[1]) as f32))
    }

    fn anchors(&self, id: &str) -> Vec<Pos2> {
        let Some(t) = self.live_element(id) else { return Vec::new() };
        // a port has one place for an end (DRAW-037)
        match self.port_end(t) {
            Some((_, point)) => vec![point],
            None => anchor_ratios(&t.kind).into_iter().map(|ratio| anchor_point(t.bounds(), ratio)).collect(),
        }
    }

    fn items_within(&mut self, area: Rect) -> Vec<String> {
        let ids: Vec<String> = self.scene.shown().filter(|e| area.contains_rect(e.bounds())).map(|e| e.id.clone()).collect();
        self.whole_groups(&ids)
    }

    fn begin_step(&mut self) {
        self.snapshot();
    }

    fn undo(&mut self) {
        DrawingDoc::undo(self);
    }

    fn redo(&mut self) {
        DrawingDoc::redo(self);
    }

    fn history(&self) -> Option<(bool, bool)> {
        self.read_only.is_none().then(|| (self.history.can_undo(), self.history.can_redo()))
    }

    fn pick(&mut self, id: &str, toggle: bool) {
        DrawingDoc::pick(self, id, toggle);
    }

    fn clear_selection(&mut self) {
        self.ed.selection.clear();
        self.entered = None;
    }

    fn ring_items(&self) -> Vec<RingItem> {
        DrawingDoc::ring_items(self)
    }

    fn ring_name(&self, item: &RingItem) -> String {
        DrawingDoc::ring_name(self, item)
    }

    fn connect_start(&self, ids: &[String]) -> Result<Start, String> {
        DrawingDoc::connect_start(self, ids)
    }

    fn connect_shapes(&self) -> Vec<Plain> {
        DrawingDoc::connect_shapes(self)
    }

    fn connect_ends(&self, id: &str) -> [CableEnd; 2] {
        DrawingDoc::connect_ends(self, id)
    }

    fn connect_point(&self, target: &Handle, toward: Pos2) -> Option<Snap> {
        DrawingDoc::connect_point(self, target, toward)
    }

    fn deselect(&mut self) {
        self.ed.selection.clear();
    }

    fn is_inside(&self) -> bool {
        self.entered.is_some()
    }

    fn leave_group(&mut self) {
        DrawingDoc::leave_group(self);
    }

    fn select_all(&mut self) {
        self.ed.selection = self.scene.shown().map(|e| e.id.clone()).collect();
    }

    fn enter_group(&mut self, id: &str) -> bool {
        DrawingDoc::enter_group(self, id)
    }

    fn enter_selected_group(&mut self, id: &str) -> bool {
        DrawingDoc::enter_selected_group(self, id)
    }

    fn select_only_changes(&self, id: &str) -> bool {
        DrawingDoc::select_only_changes(self, id)
    }

    fn keep_selection(&mut self) {
        DrawingDoc::keep_selection(self);
    }

    fn restore_selection(&mut self) {
        DrawingDoc::restore_selection(self);
    }

    fn entered_bounds(&self) -> Option<Rect> {
        DrawingDoc::entered_bounds(self)
    }

    fn hold(&mut self, ids: &[String]) -> bool {
        let (free, fixed) = self.split_fixed(ids);
        if !fixed.is_empty() {
            self.say_fixed();
        }
        self.still = fixed;
        self.held = self.scene.shown().filter(|e| free.contains(&e.id)).cloned().collect();
        self.kept_form = self.form_of_held();
        !self.held.is_empty()
    }

    fn detach_unselected(&mut self) {
        DrawingDoc::detach_unselected(self);
    }

    fn cables_out(&self, ids: &[String]) -> Vec<(String, crate::diagram_canvas::Cable)> {
        DrawingDoc::cables_out(self, ids)
    }

    fn shape_boxes(&self, ids: &[String]) -> (Vec<Rect>, Vec<Rect>) {
        DrawingDoc::shape_boxes(self, ids)
    }

    fn cable_shape(&self, id: &str) -> Result<String, String> {
        DrawingDoc::cable_shape(self, id)
    }

    fn has_right_angles(&self, id: &str) -> bool {
        self.live_element(id).is_some_and(elbow::is_elbow)
    }

    fn begin_item(&mut self, tool: Tool, at: Pos2) -> String {
        let e = self.new_element(element_kind(tool), at);
        let id = e.id.clone();
        self.scene.elements.push(e);
        self.scene_written();
        id
    }

    fn draw_line(&mut self, id: &str, start: Pos2, end: Pos2) {
        if let Some(e) = self.element_mut(id) {
            let d = end - start;
            e.points = vec![[0.0, 0.0], [d.x as f64, d.y as f64]];
            e.width = d.x.abs() as f64;
            e.height = d.y.abs() as f64;
        }
        self.lines_changed();
    }

    fn draw_scribble(&mut self, id: &str, start: Pos2, to: Pos2, min_step: f64) {
        if let Some(e) = self.element_mut(id) {
            let d = to - start;
            let last = e.points.last().copied().unwrap_or([0.0, 0.0]);
            if ((d.x as f64 - last[0]).powi(2) + (d.y as f64 - last[1]).powi(2)).sqrt() > min_step {
                e.points.push([d.x as f64, d.y as f64]);
            }
            let b = e.bounds();
            e.width = b.width() as f64;
            e.height = b.height() as f64;
        }
        self.lines_changed();
    }

    fn draw_box(&mut self, id: &str, area: Rect) {
        if let Some(e) = self.element_mut(id) {
            e.x = area.min.x as f64;
            e.y = area.min.y as f64;
            e.width = area.width() as f64;
            e.height = area.height() as f64;
        }
        self.changed();
    }

    fn finish_item(&mut self, id: &str, start: Option<(String, [f32; 2])>, end: Option<(String, [f32; 2])>, min: f32) {
        let line = self.scene.elements.iter().find(|e| e.id == id).filter(|e| is_path_end_kind(e));
        if let Some(long_enough) = line.map(|e| e.bounds().size().length() > min) {
            if long_enough || end.is_some() {
                if start.is_some() {
                    self.set_binding(id, true, start);
                }
                if end.is_some() {
                    self.set_binding(id, false, end);
                }
                self.update_bindings();
            }
        }
        if let Some(e) = self.element_mut(id) {
            let b = e.bounds();
            if b.width() < min && b.height() < min && e.kind != "freedraw" {
                if is_path_end_kind(e) {
                    e.points = vec![[0.0, 0.0], [100.0, 0.0]];
                    e.width = 100.0;
                } else {
                    e.width = 100.0;
                    e.height = 70.0;
                }
            }
        }
        self.touch_ids(&[id.to_string()]);
        self.changed();
    }

    fn move_end(&mut self, id: &str, start: bool, to: Pos2) {
        if let Some(e) = self.element_mut(id) {
            line_points::bake_turn(e);
            let mut abs: Vec<Pos2> = e.points.iter().map(|p| Pos2::new((e.x + p[0]) as f32, (e.y + p[1]) as f32)).collect();
            if let Some(end) = if start { abs.first_mut() } else { abs.last_mut() } {
                *end = to;
            }
            // an elbow arrow that cannot go there stays, and stays bound
            if !elbow::set_path(e, &abs) {
                return;
            }
        }
        self.set_binding(id, start, None);
        self.lines_changed();
    }

    fn attach_end(&mut self, id: &str, start: bool, target: Option<(String, [f32; 2])>) {
        // an arrow that cannot be moved was not: it stays as the file has it, down to its `updated`
        if self.scene.elements.iter().find(|e| e.id == id).is_some_and(elbow::stuck) {
            return;
        }
        let to = target.as_ref().and_then(|t| Some(anchor_point(self.scene.shown().find(|e| e.id == t.0)?.bounds(), t.1)));
        // an elbow arrow is not tied to a place it cannot reach; a free end was let go of while it was dragged
        if self.scene.elements.iter().find(|e| e.id == id).is_some_and(|e| elbow::reaches(e, start, to)) {
            self.set_binding(id, start, target);
        }
        self.update_bindings();
        // the line only, as these gestures always wrote it (DRAW-029)
        self.touch_ids(&[id.to_string()]);
        self.changed();
    }

    fn move_by(&mut self, by: Vec2) {
        let moving = self.moving();
        for e in self.scene.elements.iter_mut().filter(|e| moving.contains(&e.id)) {
            e.x += by.x as f64;
            e.y += by.y as f64;
        }
        self.changed();
    }

    fn resize_rule(&self) -> Keep {
        self.kept_form.keep
    }

    fn resize(&mut self, id: &str, anchor: Pos2, to: Pos2) {
        let Some(orig) = self.held.iter().find(|e| e.id == id).cloned() else { return };
        let ob = orig.bounds();
        let nr = Rect::from_two_pos(anchor, to);
        let sy = if ob.height() > 0.5 { nr.height() / ob.height() } else { 1.0 };
        if let Some(e) = self.element_mut(id) {
            // Only a scribble gets here with points: a single line or arrow has end
            // handles instead, and a selection of several has no resize box (#88).
            if e.is_linear() {
                e.points = DrawingDoc::scaled_points(&orig, nr, anchor, to);
            }
            e.x = nr.min.x as f64;
            e.y = nr.min.y as f64;
            if e.kind == "text" {
                // the box stays within reach, whatever the factor (the font has its own limit)
                let s = (sy.max(0.1) as f64).min(f64::from(REACH - HAND_REACH) / orig.width.max(orig.height).max(1.0));
                e.font_size = Some((orig.font_size.unwrap_or(20.0) * s).clamp(4.0, 400.0));
                e.width = orig.width * s;
                e.height = orig.height * s;
            } else {
                e.width = nr.width() as f64;
                e.height = nr.height() as f64;
            }
        }
        self.changed();
    }

    fn scale(&mut self, anchor: Pos2, kx: f32, ky: f32) {
        let fx = |v: f64| anchor.x as f64 + (v - anchor.x as f64) * kx as f64;
        let fy = |v: f64| anchor.y as f64 + (v - anchor.y as f64) * ky as f64;
        for o in &self.held {
            let Some(e) = self.scene.elements.iter_mut().find(|e| e.id == o.id) else { continue };
            if let Some(tie) = self.kept_form.tied(&o.id) {
                // a part of a device keeps its form and goes where the place it is tied to goes (DRAW-054)
                let width: Option<&dyn Fn(f64) -> f64> = if tie.across { Some(&fx) } else { None };
                resize::follow(e, o, tie.at, [fx(tie.at[0]), fy(tie.at[1])], f64::from(kx.abs().min(ky.abs())), width);
            } else if o.is_linear() && !o.points.is_empty() {
                let abs: Vec<Pos2> = o.points.iter().map(|p| Pos2::new(fx(o.x + p[0]) as f32, fy(o.y + p[1]) as f32)).collect();
                set_abs_points(e, &abs);
                if elbow::is_elbow(o) {
                    // the whole arrow is scaled, so it stays at right angles; from the held one, so frames do not add up
                    elbow::place_segments(e, o.extra.get("fixedSegments"));
                }
            } else if o.kind == "text" {
                // the font follows the height, as when one text is resized
                let size = (o.font_size.unwrap_or(20.0) * ky.abs().max(0.1) as f64).clamp(4.0, 400.0);
                let s = size / o.font_size.unwrap_or(20.0);
                e.font_size = Some(size);
                e.width = o.width * s;
                e.height = o.height * s;
                e.x = fx(o.x + o.width / 2.0) - e.width / 2.0;
                e.y = fy(o.y + o.height / 2.0) - e.height / 2.0;
            } else {
                let (x0, x1) = (fx(o.x), fx(o.x + o.width));
                let (y0, y1) = (fy(o.y), fy(o.y + o.height));
                e.x = x0.min(x1);
                e.y = y0.min(y1);
                e.width = (x1 - x0).abs();
                e.height = (y1 - y0).abs();
            }
        }
        self.keep_the_fixed_corner(anchor);
        self.changed();
    }

    fn finish_change(&mut self) {
        let sel = self.moving();
        self.update_bindings();
        self.tidy_connections(&sel);
        self.touch_ids(&sel);
        self.changed();
    }

    fn begin_erase(&mut self) {
        self.erasing = (true, false);
    }

    fn erase(&mut self, at: Pos2, tol: f32) {
        if let Some(id) = self.topmost_hit(at, tol * 1.5) {
            let unit = self.unit_of(&id);
            let (mut gone, fixed) = self.split_fixed(&unit);
            if !fixed.is_empty() && !std::mem::replace(&mut self.erasing.1, true) {
                self.say_fixed();
            }
            if gone.is_empty() {
                return;
            }
            if std::mem::take(&mut self.erasing.0) {
                self.snapshot();
            }
            for e in self.scene.elements.iter_mut().filter(|e| gone.contains(&e.id)) {
                e.is_deleted = true;
            }
            self.ed.selection.retain(|s| !gone.contains(s));
            let unbound = self.unbind_deleted(&gone);
            gone.extend(unbound);
            self.touch_ids(&gone);
            self.changed();
        }
    }

    fn drop_area(&self, tool: Tool, at: Pos2) -> Rect {
        match tool {
            // as `start_text` sets it, with room for some words
            Tool::Text => {
                let size = self.ed.style.font_size as f32;
                Rect::from_min_size(at - Vec2::new(0.0, size * 0.6), Vec2::new(100.0, size * 1.25))
            }
            // a flat line, with room for its head
            Tool::Arrow | Tool::Line => Rect::from_min_size(at - Vec2::new(0.0, 10.0), Vec2::new(100.0, 20.0)),
            // as `drop_item` sets a shape
            _ => Rect::from_center_size(at, Vec2::new(100.0, 70.0)),
        }
    }

    fn drop_item(&mut self, tool: Tool, at: Pos2) {
        self.snapshot();
        let mut e = self.new_element(element_kind(tool), at);
        if tool == Tool::Draw {
            e.points = vec![[0.0, 0.0]];
        } else if matches!(tool, Tool::Arrow | Tool::Line) {
            e.points = vec![[0.0, 0.0], [100.0, 0.0]];
            e.width = 100.0;
        } else {
            e.x -= 50.0;
            e.y -= 35.0;
            e.width = 100.0;
            e.height = 70.0;
        }
        self.ed.selection = vec![e.id.clone()];
        self.scene.elements.push(e);
        self.changed();
    }

    fn type_at(&mut self, at: Pos2, tol: f32) {
        let hit_text = self.text_at(at, tol);
        self.start_text(at, hit_text);
    }

    fn open_at(&mut self, at: Pos2, tol: f32) {
        let hit_text = self.text_at(at, tol);
        let free_text = hit_text.clone().filter(|id| self.scene.live().any(|e| e.id == *id && container_of(e).is_none()));
        // a label (inside a shape or on a line or arrow) edits the label of its container
        let labelled = hit_text.and_then(|id| self.live_element(&id).and_then(container_of)).filter(|c| self.can_label(c));
        let shape = labelled.or_else(|| self.topmost_hit(at, tol).filter(|id| self.can_label(id)));
        match (free_text, shape) {
            (Some(t), _) => self.start_text(at, Some(t)),
            (None, Some(sid)) => self.edit_label(&sid),
            (None, None) => self.start_text(at, None),
        }
    }

    fn can_label(&self, id: &str) -> bool {
        self.live_element(id).is_some_and(is_labelable)
    }

    fn edit_label(&mut self, id: &str) {
        DrawingDoc::edit_label(self, id);
    }

    fn text_to_edit(&self, at: Option<Pos2>) -> Option<String> {
        if let [id] = self.ed.selection.as_slice() {
            let takes_text = self.can_label(id) || self.live_element(id).is_some_and(|e| e.kind == "text" && container_of(e).is_none());
            return takes_text.then(|| id.clone());
        }
        // a selected device keeps being one thing: of its texts, the one at the point
        let id = self.hit(at?, 6.0 / self.ed.camera.zoom)?;
        let device = self.selection_units().len() == 1 && self.ed.selection.contains(&id) && self.is_at_device(&id);
        (device && self.live_element(&id).is_some_and(|e| e.kind == "text")).then_some(id)
    }

    fn edit_text(&mut self, id: &str) {
        match self.live_element(id).filter(|e| e.kind == "text").map(|e| Pos2::new(e.x as f32, e.y as f32)) {
            Some(at) => self.start_text(at, Some(id.to_string())),
            None => DrawingDoc::edit_label(self, id),
        }
    }

    fn live_text(&mut self) -> Option<String> {
        self.box_of_a_live_element()
    }

    fn text_box(&self, id: &str) -> Option<TextBox> {
        let e = self.scene.elements.iter().find(|e| e.id == id)?;
        let container = container_of(e).and_then(|c| self.scene.elements.iter().find(|x| x.id == c).map(|x| (x.bounds(), label_center(x))));
        Some(TextBox { font: font_id_for(font_family_of(e), 1.0).family, size: e.font_size.unwrap_or(20.0), color: e.stroke_color.clone(), container, at: Pos2::new(e.x as f32, e.y as f32) })
    }

    fn typed(&mut self, ctx: &egui::Context) {
        self.sync_box(ctx);
    }

    fn commit_text(&mut self, ui: &Ui) {
        DrawingDoc::commit_text(self, ui);
    }

    fn panel(&self) -> PanelState {
        let first = self.scene.live().find(|e| self.ed.selection.contains(&e.id));
        let kind = match first {
            Some(e) => e.kind.clone(),
            None => element_kind(self.ed.tool).to_string(),
        };
        let shape = matches!(kind.as_str(), "rectangle" | "diamond" | "ellipse");
        let linear = matches!(kind.as_str(), "line" | "arrow");
        let text_el = kind == "text";
        let labelable = shape || linear;
        let label: Option<&Element> = match first {
            Some(e) if text_el => Some(e),
            Some(e) => self.label_of(&e.id).and_then(|id| self.scene.elements.iter().find(|x| x.id == id)),
            None => None,
        };
        let st = self.ed.style.clone();
        let values = Style {
            stroke: first.map(|e| e.stroke_color.clone()).unwrap_or(st.stroke),
            background: first.map(|e| e.background_color.clone()).unwrap_or(st.background),
            fill: first.map(|e| e.fill_style.clone()).unwrap_or(st.fill),
            width: first.map(|e| e.stroke_width).unwrap_or(st.width),
            stroke_style: first.map(|e| e.stroke_style.clone()).unwrap_or(st.stroke_style),
            roughness: first.map(|e| e.roughness).unwrap_or(st.roughness),
            opacity: first.map(|e| e.opacity).unwrap_or(st.opacity),
            round: first.map(|e| e.has_roundness()).unwrap_or(st.round),
            // 5 is the newer hand-drawn face; the panel has one button for both
            font_family: label.map(font_family_of).map(|f| if f == 5 { 1 } else { f }).unwrap_or(st.font_family),
            font_size: label.and_then(|e| e.font_size).unwrap_or(st.font_size),
            text_color: label.map(|e| e.stroke_color.clone()).unwrap_or(st.text_color),
            label_bg: label.map(|e| e.background_color.clone()).unwrap_or(st.label_bg),
            start_head: first.map(|e| e.arrowhead("startArrowhead")).unwrap_or(st.start_head),
            end_head: first.map(|e| e.arrowhead("endArrowhead")).unwrap_or(if kind == "arrow" { st.end_head } else { None }),
        };
        let free = text_el && first.map(|e| container_of(e).is_none()).unwrap_or(true);
        let align = label.and_then(|e| e.extra.get("textAlign").and_then(|v| v.as_str()).map(str::to_string)).unwrap_or_else(|| if free { "left".into() } else { "center".into() });
        PanelState {
            item: first.map(|e| e.id.clone()),
            outline: !text_el,
            fill: shape,
            corners: matches!(kind.as_str(), "rectangle" | "diamond"),
            line_ends: linear,
            attached: first.is_some_and(|e| binding_of(e, "startBinding").is_some() || binding_of(e, "endBinding").is_some()),
            free_text: text_el,
            labelable,
            label_missing: labelable && label.is_none() && first.is_some(),
            values,
            align,
        }
    }

    fn apply(&mut self, changes: Vec<Change>) {
        self.apply_changes(changes);
    }

    fn reorder_selection(&mut self, to_front: bool) {
        DrawingDoc::reorder_selection(self, to_front);
    }

    fn duplicate_selection(&mut self) {
        DrawingDoc::duplicate_selection(self);
    }

    fn delete_selection(&mut self) {
        DrawingDoc::delete_selection(self);
    }

    fn copy(&self, vault: &crate::vault::Vault) -> Result<crate::draw_editor::Copied, String> {
        self.copy_selection(vault)
    }

    fn paste(&mut self, text: &str, kept: &[(String, String)], at: Pos2) -> Result<Option<String>, String> {
        self.paste_text(text, kept, at)
    }

    fn fixed_reason(&self, make: bool) -> Option<String> {
        DrawingDoc::fixed_reason(self, make)
    }

    fn can_group(&self) -> bool {
        DrawingDoc::can_group(self)
    }

    fn can_ungroup(&self) -> bool {
        DrawingDoc::can_ungroup(self)
    }

    fn group_selection(&mut self) {
        DrawingDoc::group_selection(self);
    }

    fn ungroup_selection(&mut self) {
        DrawingDoc::ungroup_selection(self);
    }

    fn auto_arrange(&mut self) {
        DrawingDoc::auto_arrange(self);
    }

    fn spread(&mut self, factor: f32) {
        self.spread_shapes(factor);
    }

    fn arranges_selection(&self) -> bool {
        self.scene.live().filter(|e| is_bindable(e) && self.ed.selection.contains(&e.id)).count() >= 2
    }

    fn measure(&self, ctx: &egui::Context) -> Box<Measure<'static>> {
        let (ctx, family) = (ctx.clone(), self.ed.style.font_family);
        Box::new(move |text: &str, size: f32| shape_insert::width_of(&ctx, family, text, size))
    }

    fn selected_devices(&self) -> Option<Vec<crate::shapes::board::Handle>> {
        if self.ed.selection.is_empty() {
            return None;
        }
        let selected: std::collections::HashSet<&str> = self.ed.selection.iter().map(String::as_str).collect();
        let known = self.reading();
        let Some(page) = known.board.pages.first() else { return Some(vec![]) };
        let group_of: std::collections::HashMap<&str, usize> = known.parts.iter().enumerate().map(|(i, p)| (p.group.as_str(), i)).collect();
        // a part picked inside a device means the device
        let chosen = self.scene.live().filter(|e| selected.contains(e.id.as_str()));
        let mine: std::collections::BTreeSet<usize> = chosen.filter_map(|e| board::groups(e).into_iter().find_map(|g| group_of.get(g).copied())).collect();
        Some(mine.into_iter().filter_map(|i| page.devices.get(i)).map(|d| d.handle.clone()).collect())
    }

    fn device_boxes(&self) -> Vec<Rect> {
        let bodies = self.scene.shown().filter(|e| matches!(board::read_label(e), Some(Label::Device(_))));
        bodies.map(|e| e.bounds().expand(crate::shapes::PORT_SIZE / 2.0)).collect()
    }

    fn shape_size(&self, ctx: &egui::Context, shape: &crate::shapes::Shape, article: Option<&str>) -> Vec2 {
        let picture = crate::shapes::look(shape, article, &|text, size| self.text_width(ctx, text, size));
        Vec2::new(picture.width, picture.height) + Vec2::splat(crate::shapes::PORT_SIZE)
    }
}

impl BoardFile for DrawingDoc {
    fn board(&self) -> Rc<Board> {
        self.reading().board.clone()
    }

    fn stamp(&self) -> u64 {
        self.revision
    }

    // a drawing keeps devices and their details the same way, so what is asked for makes no difference
    fn refuses(&self, _: Ask) -> Option<Refused> {
        if self.error.is_some() {
            return Some(Refused::Unreadable);
        }
        (self.read_only.is_some() || crate::drawing::canvas::is_canvas_path(&self.rel)).then_some(Refused::ReadOnly)
    }

    fn apply_step(&mut self, step: &Step, measure: &Measure) -> Result<(), Refused> {
        self.carry_out(step, measure)
    }

    fn parts_of(&self, devices: &[crate::shapes::board::Handle]) -> Vec<Option<crate::shapes::update::FileDevice>> {
        self.held_devices(devices).into_iter().map(|held| held.map(|h| h.device)).collect()
    }
}
