//! One frame of the editor: the canvas with its items, the pointer and the keys, and the toolbar, panel and bars over it.

use super::{bars, clip, connect, credits, keys, menu, nudge, overlay, panel, pointer, points, ring, text, tool, Document, Drag, Tool};
use crate::diagram_canvas::{canvas_background, paint_grid};
use crate::editor::EditorAction;
use crate::vault::Vault;
use eframe::egui::{CornerRadius, Key, PointerButton, Sense, Ui};

/// What lies above the board and its bars: the right-click menu and the lists of "Connect…".
fn lists<D: Document>(doc: &mut D, ui: &Ui) {
    menu::show(doc, ui);
    connect::show(doc, ui);
}

pub fn show<D: Document>(doc: &mut D, ui: &mut Ui, dark: bool, vault: &Vault) -> Option<D::Action> {
    let mut action = None;
    doc.editor_mut().ui_rects.clear();
    // first, so that the canvas and its bars end above it
    if let Some(url) = credits::strip(doc, ui) {
        action = Some(D::box_action(EditorAction::OpenUrl(url)));
    }
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    doc.editor_mut().canvas = rect;
    doc.editor_mut().ui_rects.push("canvas", rect);
    let bg = canvas_background(dark);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, bg);
    // the camera is taken out so that the bounds are asked for only when the view is fitted
    if let Some(free) = bars::room_to_fit(doc, rect, dark) {
        let mut camera = std::mem::take(&mut doc.editor_mut().camera);
        camera.fit_once(free, || doc.content_bounds());
        doc.editor_mut().camera = camera;
    }

    let typing = panel::keys_to_canvas(doc, ui, &resp);
    points::forget_stale(doc.editor_mut());
    keys::keyboard_of_canvas(doc, ui, &resp, typing, vault);

    doc.editor_mut().camera.wheel(ui, rect, &resp);
    let view = doc.editor().camera.view(rect);
    paint_grid(&painter, rect, &view, dark);
    let on_link = doc.paint(ui, &view, dark, &resp, &painter, vault);
    nudge::painted(doc);

    // ---- pointer
    let space_down = !typing && ui.input(|i| i.key_down(Key::Space));
    let middle = ui.input(|i| i.pointer.middle_down());
    let tol = 6.0 / doc.editor().camera.zoom;
    let shift = ui.input(|i| i.modifiers.shift);
    // Shift and Ctrl (Cmd on macOS) add to the selection (DRAW-058); only Shift changes what a drag draws
    let add = shift || ui.input(|i| i.modifiers.command);

    // a drag with the right button does nothing: it opens the menu (DRAW-040)
    if resp.drag_started_by(PointerButton::Primary) || resp.drag_started_by(PointerButton::Middle) {
        // start where the button went down, not where the drag was first noticed
        if let Some(sp) = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()) {
            if doc.editor().editing_text.is_some() {
                doc.commit_text(ui);
            }
            let wp = view.to_world(sp);
            if space_down || middle || doc.editor().tool == Tool::Hand {
                doc.editor_mut().drag = Drag::Pan;
            } else {
                let only = shift && !ui.input(|i| i.modifiers.command);
                pointer::begin_drag(doc, sp, wp, &view, tol, (add, only));
            }
        }
    }
    if resp.dragged() {
        if let Some(sp) = ui.input(|i| i.pointer.interact_pos()) {
            pointer::continue_drag(doc, ui, view.to_world(sp), tol, shift);
        }
    }
    if resp.drag_stopped() {
        pointer::end_drag(doc);
    }
    if resp.secondary_clicked() {
        if let Some(sp) = resp.interact_pointer_pos() {
            menu::right_click(doc, ui, &view, sp);
        }
    }
    // with a key that adds, a quick second click is just another click and goes into nothing
    let double = resp.double_clicked() && !add;
    if resp.clicked() && !double {
        doc.keep_selection();
    }
    if resp.clicked() || double {
        if let Some(sp) = resp.interact_pointer_pos() {
            // a click on a link mark follows the link
            let follow = if resp.clicked() && doc.editor().editing_text.is_none() { doc.follow(ui, &view, sp, tol) } else { None };
            if follow.is_some() {
                action = follow;
            } else {
                pointer::click(doc, ui, view.to_world(sp), tol, add, double);
            }
        }
    }

    ring::take_keyboard(doc, &resp);

    if let Some(a) = text::text_editor(doc, ui, &painter, &view, dark, vault) {
        action = Some(a);
    }
    ring::give_back(doc, ui, &resp);
    overlay::paint_selection(doc, &painter, &view, dark, bg);
    overlay::paint_guides(doc, ui, &painter, &view);
    crate::clickable::focus_ring(ui, &resp);
    if resp.hovered() {
        overlay::set_cursor(doc, ui, &view, space_down, on_link, tol);
    }

    tool::toolbar(doc, ui, rect);
    panel::properties(doc, ui, rect, dark);
    bars::zoom_bar(doc, ui, rect);
    bars::arrange_bar(doc, ui, rect, dark);
    bars::legend(doc, ui, rect, dark);
    ring::paint(doc, ui, &resp, &painter);
    lists(doc, ui);
    if let Some(at) = doc.editor_mut().follow.take() {
        action = doc.link_action(at).or(action);
    }
    if let Some(url) = credits::notices(doc, ui) {
        action = Some(D::box_action(EditorAction::OpenUrl(url)));
    }
    if let Some(said) = clip::run(doc, ui, vault).or_else(|| doc.editor_mut().said.take()) {
        action = Some(D::box_action(EditorAction::Say(said)));
    }
    action
}
