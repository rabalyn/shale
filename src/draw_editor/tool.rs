//! The tools of the editor and their toolbar.

use super::bars::floating;
use super::Document;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Hand,
    Rectangle,
    Diamond,
    Ellipse,
    Arrow,
    Line,
    Draw,
    Text,
    Eraser,
}

impl Tool {
    pub const ALL: [Tool; 10] = [Tool::Hand, Tool::Select, Tool::Rectangle, Tool::Diamond, Tool::Ellipse, Tool::Arrow, Tool::Line, Tool::Draw, Tool::Text, Tool::Eraser];
    fn name(self) -> &'static str {
        match self {
            Tool::Hand => "Hand (move the drawing) — 1 or H, or hold Space",
            Tool::Select => "Selection — 2 or V",
            Tool::Rectangle => "Rectangle — 3 or R",
            Tool::Diamond => "Diamond — 4 or D",
            Tool::Ellipse => "Ellipse — 5 or O",
            Tool::Arrow => "Arrow — 6 or A (start or end on a shape to connect it)",
            Tool::Line => "Line — 7 or L (start or end on a shape to connect it)",
            Tool::Draw => "Draw — 8 or P",
            Tool::Text => "Text — 9 or T",
            Tool::Eraser => "Eraser — 0 or E",
        }
    }
    fn key(self) -> &'static str {
        match self {
            Tool::Hand => "1",
            Tool::Select => "2",
            Tool::Rectangle => "3",
            Tool::Diamond => "4",
            Tool::Ellipse => "5",
            Tool::Arrow => "6",
            Tool::Line => "7",
            Tool::Draw => "8",
            Tool::Text => "9",
            Tool::Eraser => "0",
        }
    }
}

pub(super) fn toolbar<D: Document>(doc: &mut D, ui: &mut Ui, canvas: Rect) {
    let offered = doc.editor().shapes.button;
    let last = doc.editor().bar_sizes.tools;
    let place = |size: Vec2| Pos2::new(canvas.center().x - size.x / 2.0, canvas.min.y + 10.0);
    // on a panel: the theme's colours, the tool that is on as a chosen row (DRAW-052)
    let visuals = ui.visuals();
    let (fg, on, on_fill, hover) = (visuals.text_color(), visuals.selection.stroke.color, visuals.selection.bg_fill, visuals.widgets.hovered.weak_bg_fill);
    let mut commit = false;
    let ed = doc.editor_mut();
    let size = floating(ui, canvas, "toolbar-block", last, place, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let (lr, lresp) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
        let lresp = crate::clickable::pointer(lresp);
        if ed.tool_locked {
            ui.painter().rect_filled(lr, CornerRadius::same(6), on_fill);
        }
        paint_lock_icon(ui.painter(), lr.shrink(10.0), if ed.tool_locked { on } else { fg }, ed.tool_locked);
        crate::clickable::focus_ring(ui, &lresp);
        ed.ui_rects.push("lock", lr);
        if lresp.on_hover_text("Keep the selected tool active after drawing").clicked() {
            ed.tool_locked = !ed.tool_locked;
        }
        ui.separator();
        for t in Tool::ALL {
            let (tr, tresp) = ui.allocate_exact_size(Vec2::new(36.0, 34.0), Sense::click());
            let tresp = crate::clickable::pointer(tresp);
            ed.ui_rects.push(format!("tool:{t:?}"), tr);
            let active = ed.tool == t;
            if active {
                ui.painter().rect_filled(tr, CornerRadius::same(6), on_fill);
            } else if tresp.hovered() {
                ui.painter().rect_filled(tr, CornerRadius::same(6), hover);
            }
            let ic = if active { on } else { fg };
            paint_tool_icon(ui.painter(), tr.shrink2(Vec2::new(11.0, 10.0)), t, ic);
            let k = t.key();
            if !k.is_empty() {
                ui.painter().text(tr.right_bottom() - Vec2::new(3.0, 1.0), Align2::RIGHT_BOTTOM, k, crate::theme::mark_font(), ic);
            }
            crate::clickable::focus_ring(ui, &tresp);
            if tresp.on_hover_text(t.name()).clicked() {
                ed.tool = t;
                commit = true;
            }
        }
        if let Some(open) = offered {
            ui.separator();
            shapes_button(ui, ed, open);
        }
    });
    ed.bar_sizes.tools = size;
    ed.ui_rects.push("bar:tools", Rect::from_min_size(place(size), size));
    if commit && doc.editor().editing_text.is_some() {
        doc.commit_text(ui);
    }
}

/// Opens and closes the shape panel (SHAPE-018); the panel reads the request in the next frame.
fn shapes_button(ui: &mut Ui, ed: &mut super::Editor, open: bool) {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(36.0, 34.0), Sense::click());
    let resp = crate::clickable::pointer(resp);
    ed.ui_rects.push("shapes", r);
    if open {
        ui.painter().rect_filled(r, CornerRadius::same(6), ui.visuals().selection.bg_fill);
    } else if resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(6), ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let s = Stroke::new(1.6, if open { ui.visuals().selection.stroke.color } else { ui.visuals().text_color() });
    // a device: a box with a port on each side
    let body = r.shrink2(Vec2::new(11.0, 9.0));
    ui.painter().rect_stroke(body, CornerRadius::same(2), s, StrokeKind::Middle);
    for x in [body.min.x, body.max.x] {
        ui.painter().circle_filled(Pos2::new(x, body.center().y), 2.5, s.color);
    }
    crate::clickable::focus_ring(ui, &resp);
    if resp.on_hover_text(crate::i18n::tr("shapes-button")).clicked() {
        ed.shapes.toggle = true;
        ui.ctx().request_repaint();
    }
}

// ---------------------------------------------------------------------------------------------
// Icons (painted, so no icon font is needed)

fn paint_lock_icon(p: &egui::Painter, r: Rect, c: Color32, locked: bool) {
    let s = Stroke::new(1.5, c);
    let body = Rect::from_min_max(Pos2::new(r.min.x, r.center().y - 1.0), Pos2::new(r.max.x, r.max.y));
    p.rect_stroke(body, CornerRadius::same(2), s, StrokeKind::Middle);
    let top = body.min.y;
    let l = body.min.x + 3.0;
    let rr = body.max.x - 3.0;
    let right_end = if locked { top } else { top - 3.0 };
    p.add(Shape::line(vec![Pos2::new(l, top), Pos2::new(l, r.min.y + 3.0), Pos2::new((l + rr) / 2.0, r.min.y), Pos2::new(rr, r.min.y + 3.0), Pos2::new(rr, right_end)], s));
}

fn paint_tool_icon(p: &egui::Painter, r: Rect, t: Tool, c: Color32) {
    let s = Stroke::new(1.6, c);
    let cx = r.center();
    let o = r.min;
    match t {
        Tool::Select => {
            let pts = vec![o + Vec2::new(2.0, 0.0), o + Vec2::new(2.0, 13.0), o + Vec2::new(5.5, 10.0), o + Vec2::new(8.0, 15.0), o + Vec2::new(10.0, 14.0), o + Vec2::new(7.5, 9.0), o + Vec2::new(12.0, 9.0)];
            p.add(Shape::closed_line(pts, s));
        }
        Tool::Hand => {
            for i in 0..4 {
                let x = r.min.x + 2.5 + i as f32 * 3.2;
                let top = r.min.y + if i == 0 || i == 3 { 3.0 } else { 0.5 };
                p.line_segment([Pos2::new(x, top), Pos2::new(x, cx.y + 1.0)], s);
            }
            p.rect_stroke(Rect::from_min_max(Pos2::new(r.min.x + 1.0, cx.y), Pos2::new(r.max.x - 1.0, r.max.y)), CornerRadius::same(4), s, StrokeKind::Middle);
        }
        Tool::Rectangle => {
            p.rect_stroke(r.shrink(0.5), CornerRadius::same(3), s, StrokeKind::Middle);
        }
        Tool::Diamond => {
            p.add(Shape::closed_line(vec![Pos2::new(cx.x, r.min.y - 1.0), Pos2::new(r.max.x + 1.0, cx.y), Pos2::new(cx.x, r.max.y + 1.0), Pos2::new(r.min.x - 1.0, cx.y)], s));
        }
        Tool::Ellipse => {
            p.circle_stroke(cx, r.width().min(r.height()) / 2.0 + 0.5, s);
        }
        Tool::Arrow => {
            let a = Pos2::new(r.min.x, cx.y);
            let b = Pos2::new(r.max.x, cx.y);
            p.line_segment([a, b], s);
            p.line_segment([b, b + Vec2::new(-5.0, -4.0)], s);
            p.line_segment([b, b + Vec2::new(-5.0, 4.0)], s);
        }
        Tool::Line => {
            p.line_segment([Pos2::new(r.min.x, cx.y), Pos2::new(r.max.x, cx.y)], s);
        }
        Tool::Draw => {
            let a = Pos2::new(r.min.x + 1.0, r.max.y - 1.0);
            let b = Pos2::new(r.max.x - 1.0, r.min.y + 1.0);
            p.add(Shape::closed_line(vec![a, b + Vec2::new(-2.0, -0.5), b, b + Vec2::new(0.5, 2.0), a + Vec2::new(3.0, -0.5)], s));
        }
        Tool::Text => {
            p.text(cx, Align2::CENTER_CENTER, "A", FontId::proportional(r.height() + 4.0), c);
        }
        Tool::Eraser => {
            let pts = vec![o + Vec2::new(0.0, 9.0), o + Vec2::new(8.0, 1.0), o + Vec2::new(14.0, 7.0), o + Vec2::new(7.0, 14.0), o + Vec2::new(4.0, 14.0)];
            p.add(Shape::closed_line(pts, s));
            p.line_segment([o + Vec2::new(4.0, 5.0), o + Vec2::new(10.0, 11.0)], s);
        }
    }
}
