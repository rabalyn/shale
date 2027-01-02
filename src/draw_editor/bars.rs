//! The bars that float on the board: zoom with undo and redo, and the arrangement of the shapes. Each, and the toolbar, is as wide
//! as what it draws and goes on to another row where the canvas is too narrow (DRAW-048).

use super::{Document, LineColouring};
use crate::diagram_canvas::{blocker, canvas_background, canvas_ink, panel_frame, zoom_buttons};
use crate::i18n::tr;
use eframe::egui::{self, Align2, Pos2, Rect, Ui, UiBuilder, Vec2};

/// The room between a bar and the edge of the canvas.
const EDGE: f32 = 10.0;
/// The room between two bars.
const BETWEEN: f32 = 8.0;

/// A bar on the board: at most as wide as `canvas` less its edges, its buttons on more rows where they do not fit. It is placed by
/// the size it had when it was last drawn (`last`; a changed size draws the frame again). Returns its size now.
pub(super) fn floating(ui: &mut Ui, canvas: Rect, salt: &str, last: Vec2, place: impl FnOnce(Vec2) -> Pos2, add: impl FnOnce(&mut Ui)) -> Vec2 {
    let min = place(last);
    // registered before the buttons: egui gives a click to the widget added last
    blocker(ui, Rect::from_min_size(min, last), salt);
    let room = Vec2::new((canvas.width() - 2.0 * EDGE).max(0.0), canvas.height());
    let mut child = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(min, room)));
    let size = panel_frame(child.visuals()).show(&mut child, |ui| ui.horizontal_wrapped(add)).response.rect.size();
    if (size - last).abs().max_elem() > 0.5 {
        ui.ctx().request_discard("a floating bar changed its size");
    }
    size
}

/// Whether the two bottom bars do not fit side by side, so the arrange bar stands above the zoom bar.
fn stacked(canvas: Rect, zoom: Vec2, arrange: Vec2) -> bool {
    zoom.x + arrange.x + 2.0 * EDGE + BETWEEN > canvas.width()
}

/// How much of the lower edge of the canvas the bottom bars take, with the room below them.
pub(super) fn bottom_room(canvas: Rect, zoom: Vec2, arrange: Vec2) -> f32 {
    let height = if stacked(canvas, zoom, arrange) { zoom.y + BETWEEN + arrange.y } else { zoom.y.max(arrange.y) };
    EDGE + height
}

/// The zoom controls, and Undo and Redo for a file that can be changed.
pub fn zoom_bar<D: Document>(doc: &mut D, ui: &mut Ui, canvas: Rect) {
    let last = doc.editor().bar_sizes.zoom;
    let place = |size: Vec2| Pos2::new(canvas.min.x + EDGE, canvas.max.y - EDGE - size.y);
    let size = floating(ui, canvas, "zoom-block", last, place, |ui| {
        let ed = doc.editor_mut();
        zoom_buttons(ui, canvas, &mut ed.camera, &mut ed.ui_rects);
        // (a read-only board has no undo, but is looked at like any other)
        if doc.history().is_some() {
            ui.separator();
            let can_undo = doc.history().is_some_and(|h| h.0);
            let b = ui.add_enabled(can_undo, egui::Button::new("Undo"));
            doc.editor_mut().ui_rects.push("undo", b.rect);
            if b.on_hover_text("Ctrl+Z").clicked() {
                doc.undo();
            }
            let can_redo = doc.history().is_some_and(|h| h.1);
            let b = ui.add_enabled(can_redo, egui::Button::new("Redo"));
            doc.editor_mut().ui_rects.push("redo", b.rect);
            if b.on_hover_text("Ctrl+Shift+Z").clicked() {
                doc.redo();
            }
        }
        ui.separator();
        cable_button(doc, ui);
    });
    let ed = doc.editor_mut();
    ed.bar_sizes.zoom = size;
    ed.ui_rects.push("bar:zoom", Rect::from_min_size(place(size), size));
}

/// The button of the coloured cables, which turns the last way on and off, and the arrow with all three ways (DRAW-056).
fn cable_button<D: Document>(doc: &mut D, ui: &mut Ui) {
    let now = doc.line_colouring();
    let b = ui.selectable_label(now != LineColouring::Off, tr("drawing-cable-colours"));
    doc.editor_mut().ui_rects.push("cable-colours", b.rect);
    if b.on_hover_text(tr("drawing-cable-colours-hint")).clicked() {
        doc.toggle_coloured_lines();
        ui.ctx().request_repaint();
    }
    let mut rects: Vec<(&str, Rect)> = Vec::new();
    let mut chosen = None;
    let arrow = ui.menu_button("⏷", |ui| {
        let ways = [("cable-colours:off", LineColouring::Off, tr("drawing-cables-off")), ("cable-colours:own", LineColouring::Own, tr("drawing-cables-own")), ("cable-colours:kind", LineColouring::ByKind, tr("drawing-cables-kind"))];
        for (name, way, words) in ways {
            let b = ui.selectable_label(now == way, words);
            rects.push((name, b.rect));
            if b.clicked() {
                chosen = Some(way);
            }
        }
    });
    rects.push(("cable-colours:arrow", arrow.response.rect));
    arrow.response.on_hover_text(tr("drawing-cable-colours-ways"));
    for (name, rect) in rects {
        doc.editor_mut().ui_rects.push(name, rect);
    }
    if let Some(way) = chosen {
        doc.set_line_colouring(way);
        ui.ctx().request_repaint();
    }
}

/// The legend of the colours that have a meaning (DRAW-056): at the upper right, below the row of the toolbar, where no bar or panel
/// stands. It takes the pointer only where it is.
pub fn legend<D: Document>(doc: &mut D, ui: &mut Ui, canvas: Rect, dark: bool) {
    let rows = doc.line_legend(dark);
    if rows.is_empty() {
        doc.editor_mut().bar_sizes.legend = Vec2::ZERO;
        return;
    }
    let sizes = doc.editor().bar_sizes;
    let last = sizes.legend;
    let top = canvas.min.y + (sizes.tools.y + 20.0).max(72.0);
    let place = |size: Vec2| Pos2::new(canvas.max.x - EDGE - size.x, top);
    let min = place(last);
    blocker(ui, Rect::from_min_size(min, last), "legend-block");
    // no higher than to the bottom bars; what does not fit is scrolled to
    let room = (canvas.max.y - bottom_room(canvas, sizes.zoom, sizes.arrange) - BETWEEN - top).max(40.0);
    let mut child = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(min, Vec2::new(canvas.width() / 2.0, room))));
    let size = panel_frame(child.visuals())
        .show(&mut child, |ui| {
            egui::ScrollArea::vertical().id_salt("legend").max_height(room - 16.0).show(ui, |ui| {
                for (colour, words) in &rows {
                    ui.horizontal(|ui| {
                        let (mark, _) = ui.allocate_exact_size(Vec2::new(18.0, 12.0), egui::Sense::hover());
                        ui.painter().rect_filled(mark.expand2(Vec2::new(2.0, 1.0)), 2.0, canvas_background(dark));
                        ui.painter().hline(mark.x_range(), mark.center().y, egui::Stroke::new(3.0, *colour));
                        ui.label(words);
                    });
                }
            });
        })
        .response
        .rect
        .size();
    if (size - last).abs().max_elem() > 0.5 {
        ui.ctx().request_discard("the legend changed its size");
    }
    let ed = doc.editor_mut();
    ed.bar_sizes.legend = size;
    ed.ui_rects.push("legend", Rect::from_min_size(place(size), size));
}

/// Where Fit puts the drawing: the canvas, less the room of the legend where the canvas is wide enough for both (DRAW-056); none
/// while a legend is there that was not measured yet, so that the drawing is fitted in the pass after.
pub fn room_to_fit<D: Document>(doc: &D, canvas: Rect, dark: bool) -> Option<Rect> {
    if doc.line_legend(dark).is_empty() {
        return Some(canvas);
    }
    let legend = doc.editor().bar_sizes.legend.x;
    if legend == 0.0 {
        return None;
    }
    let mut free = canvas;
    if (legend + EDGE) * 3.0 <= canvas.width() {
        free.max.x -= legend + EDGE;
    }
    Some(free)
}

pub(super) fn arrange_bar<D: Document>(doc: &mut D, ui: &mut Ui, canvas: Rect, dark: bool) {
    let sizes = doc.editor().bar_sizes;
    let place = |size: Vec2| {
        let y = if stacked(canvas, sizes.zoom, size) { canvas.max.y - EDGE - sizes.zoom.y - BETWEEN - size.y } else { canvas.max.y - EDGE - size.y };
        Pos2::new(canvas.max.x - EDGE - size.x, y)
    };
    let mut act: Option<u8> = None;
    let scope = if doc.arranges_selection() { "the selected shapes" } else { "all shapes" };
    let mut rects: Vec<(String, Rect)> = Vec::new();
    let size = floating(ui, canvas, "arrange-block", sizes.arrange, place, |ui| {
        let b = ui.button("Pull together");
        rects.push(("pull".into(), b.rect));
        if b.on_hover_text(format!("Pull {scope} closer, without overlapping shapes or crossing connections")).clicked() {
            act = Some(2);
        }
        let b = ui.button("Spread out");
        rects.push(("spread".into(), b.rect));
        if b.on_hover_text(format!("Push {scope} further apart (connections stay attached)")).clicked() {
            act = Some(1);
        }
        let b = ui.button("Auto arrange");
        rects.push(("arrange".into(), b.rect));
        if b.on_hover_text(format!("Arrange {scope} along their connections with as few crossing connections as possible")).clicked() {
            act = Some(0);
        }
    });
    let ed = doc.editor_mut();
    ed.bar_sizes.arrange = size;
    ed.ui_rects.extend(rects);
    let bar = Rect::from_min_size(place(size), size);
    ed.ui_rects.push("bar:arrange", bar);
    match act {
        Some(0) => doc.auto_arrange(),
        Some(1) => doc.spread(1.25),
        Some(2) => doc.spread(0.8),
        _ => {}
    }
    if let Some(msg) = &doc.editor().layout_msg {
        ui.painter().text(Pos2::new(canvas.max.x - 14.0, bar.min.y - BETWEEN), Align2::RIGHT_BOTTOM, msg, crate::theme::body_font(), canvas_ink(dark));
    }
}
