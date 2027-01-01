//! What a clickable label or row looks like and does (LAY-038, rabalyn/shale#692): the pointing
//! hand, a hover background, a focus frame and no text selection. egui labels are selectable by
//! default and a label with a click sense then shows the text cursor, so every label that is a
//! button goes through [`clickable`] ; a row built with `ui.interact` or a
//! `Frame` goes through [`button_like`]. `clickable_ui_tests.rs` guards both: a scan of the sources
//! for a raw clickable label, and a hover over every click-sensing widget of the window.
//!
//! A list box (egui's `ComboBox`) is shown with [`ComboBoxPointer`], which gives it the cursor and
//! its keys (UX-004); `list_box_ui_tests.rs` guards that no other place shows one.

pub mod canvas_focus;
pub mod menu_key;

use eframe::egui::collapsing_header::CollapsingResponse;
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{accesskit, CollapsingHeader, ComboBox, CornerRadius, CursorIcon, Id, InnerResponse, Key, Label, Modifiers, Response, Sense, Shape, StrokeKind, Ui};

/// A label that is a button: it senses clicks, cannot be selected, shows the pointing hand and
/// the hover and focus look of [`button_like`]. Sizing and wrapping stay the caller's
/// (`Label::new(…).truncate()`).
pub fn clickable(ui: &mut Ui, label: Label) -> Response {
    let bg = ui.painter().add(Shape::Noop);
    let resp = ui.add(label.sense(Sense::click()).selectable(false));
    marked(ui, bg, resp)
}

/// The look of a label that is clickable, on `resp`: its background under the pointer (in the shape `bg`, added before
/// the text), the focus outline and the hand.
pub fn marked(ui: &mut Ui, bg: eframe::egui::layers::ShapeIdx, resp: Response) -> Response {
    if resp.hovered() || resp.has_focus() {
        let v = ui.visuals();
        ui.painter().set(bg, Shape::rect_filled(resp.rect.expand(1.0), RADIUS, v.widgets.hovered.weak_bg_fill));
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(resp.rect.expand(1.0), RADIUS, ui.visuals().selection.stroke, StrokeKind::Outside);
    }
    pointer(resp)
}

/// A label that is a button when `on`, plain text when not (a name that is a note is a link, one
/// that is not stays text).
pub fn clickable_if(ui: &mut Ui, label: Label, on: bool) -> Response {
    if on {
        clickable(ui, label)
    } else {
        ui.add(label.sense(Sense::hover()))
    }
}

/// The button look of a widget that is already placed (a framed row, an image, a cell made with
/// `ui.interact(rect, id, Sense::click())`): the pointing hand (the open hand when it can be
/// dragged too), and the outline of a hovered widget, or the frame of the focus, on top of it.
pub fn button_like(ui: &Ui, resp: Response) -> Response {
    hover_ring(ui, &resp);
    pointer(resp)
}

/// The outline of a hovered widget, or the frame of its focus, drawn on top of what it painted.
/// For a widget that paints its own hover background but keeps a fixed one while it is the
/// active (selected) one: call it after the painting, so that the active one shows the hover too.
pub fn hover_ring(ui: &Ui, resp: &Response) {
    let v = ui.visuals();
    if resp.has_focus() {
        focus_ring(ui, resp);
    } else if resp.hovered() {
        ui.painter().rect_stroke(resp.rect.expand(1.0), RADIUS, v.widgets.hovered.bg_stroke, StrokeKind::Outside);
    }
}

/// The frame of the keyboard focus around `resp`, and nothing for the mouse (UX-002): egui gives a widget the focus by Tab,
/// the arrows or by code, not by a click. Every hand-painted click area calls it (or [`hover_ring`]) after painting.
pub fn focus_ring(ui: &Ui, resp: &Response) {
    if !resp.has_focus() {
        return;
    }
    let stroke = ui.visuals().selection.stroke;
    // the first row of a scroll area ends where the area clips: the clip is widened by the frame, or a side of it is cut off
    let mut painter = ui.painter().clone();
    painter.set_clip_rect(painter.clip_rect().expand(stroke.width + 1.0));
    painter.rect_stroke(resp.rect.expand(1.0), RADIUS, stroke, StrokeKind::Outside);
}

const RADIUS: CornerRadius = CornerRadius::same(3);

/// [`pointer`] and [`focus_ring`]: an area made by hand that a click opens or changes something on.
pub fn ringed(ui: &Ui, resp: Response) -> Response {
    let resp = pointer(resp);
    focus_ring(ui, &resp);
    resp
}

/// [`ringed`] for a widget that is added here.
pub fn add_ringed(ui: &mut Ui, widget: impl eframe::egui::Widget) -> Response {
    let resp = ui.add(widget);
    ringed(ui, resp)
}

/// Only the cursor of a button, for a widget that paints its own hover look (an icon button, a
/// row with its own background): the pointing hand (the open hand for a widget that is only dragged).
pub fn pointer(resp: Response) -> Response {
    let cursor = if resp.sense.senses_click() { CursorIcon::PointingHand } else { CursorIcon::Grab };
    if resp.enabled() {
        resp.on_hover_cursor(cursor)
    } else {
        resp
    }
}

/// `ComboBox::show_ui` with the pointing hand over the box (egui gives its button no cursor) and
/// the keys of a list box (UX-004): an entry chosen with Enter or Space closes the list, Esc
/// closes it without a change, and both give the keyboard back to the button. The mouse works as
/// egui has it.
pub trait ComboBoxPointer {
    /// For a list that a click with the mouse closes (egui's default): a key closes it too.
    fn show_pointer<R>(self, ui: &mut Ui, add_contents: impl FnOnce(&mut Ui) -> R) -> InnerResponse<Option<R>>;
    /// For a list that stays open for a click inside (`CloseOnClickOutside`): its entries close it
    /// themselves with `Ui::close`, so a key leaves it as the mouse does.
    fn show_pointer_staying_open<R>(self, ui: &mut Ui, add_contents: impl FnOnce(&mut Ui) -> R) -> InnerResponse<Option<R>>;
}

impl ComboBoxPointer for ComboBox<'_> {
    fn show_pointer<R>(self, ui: &mut Ui, add_contents: impl FnOnce(&mut Ui) -> R) -> InnerResponse<Option<R>> {
        show_list(self, ui, true, add_contents)
    }

    fn show_pointer_staying_open<R>(self, ui: &mut Ui, add_contents: impl FnOnce(&mut Ui) -> R) -> InnerResponse<Option<R>> {
        show_list(self, ui, false, add_contents)
    }
}

fn show_list<R>(list: ComboBox<'_>, ui: &mut Ui, closes_on_choice: bool, add_contents: impl FnOnce(&mut Ui) -> R) -> InnerResponse<Option<R>> {
    let mut chosen = false;
    let mut focus = None;
    // (the closure runs only while the list is open: a closed box costs what egui's costs)
    let shown = list.show_ui(ui, |ui| {
        focus = ui.memory(|m| m.focused());
        let out = add_contents(ui);
        chosen = chosen_by_key(ui, focus);
        if chosen && closes_on_choice {
            ui.close();
        }
        out
    });
    if shown.inner.is_some() {
        give_back(ui, shown.response.id, chosen, focus);
    }
    pointer(shown.response.clone());
    shown
}

/// Whether a widget of the list (the layer of `ui`) was clicked in this frame without the pointer:
/// Enter or Space with the keyboard on it (`focus`, as it was before the list's code ran: a
/// choice may move it on), or a click through the accessibility tree. A text field is not one:
/// Space types there.
fn chosen_by_key(ui: &Ui, focus: Option<Id>) -> bool {
    let (ctx, layer) = (ui.ctx(), ui.layer_id());
    let ids: Vec<Id> = ctx.viewport(|v| v.this_pass.widgets.get_layer(layer).map(|w| w.id).collect());
    let pressed = ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space));
    let on_an_entry = focus.is_some_and(|f| ids.contains(&f) && TextEditState::load(ctx, f).is_none());
    (pressed && on_an_entry) || ui.input(|i| ids.iter().any(|id| i.has_accesskit_action_request(*id, accesskit::Action::Click)))
}

/// After a list that was drawn: when a key closed it, the keyboard is on its `button` again,
/// unless the choice gave it to something else (`before` had it while the list was drawn), and
/// nothing drawn later in this frame sees the key.
fn give_back(ui: &mut Ui, button: Id, chosen: bool, before: Option<Id>) {
    if ComboBox::is_open(ui.ctx(), button) || !(chosen || ui.input(|i| i.key_pressed(Key::Escape))) {
        return;
    }
    ui.input_mut(|i| {
        for key in [Key::Escape, Key::Enter, Key::Space] {
            i.consume_key(Modifiers::NONE, key);
        }
    });
    if ui.memory(|m| m.focused()) == before {
        ui.memory_mut(|m| m.request_focus(button));
    }
}

/// `CollapsingHeader::show` with the pointing hand over the header.
pub trait CollapsingPointer {
    fn show_pointer<R>(self, ui: &mut Ui, add_body: impl FnOnce(&mut Ui) -> R) -> CollapsingResponse<R>;
}

impl CollapsingPointer for CollapsingHeader {
    fn show_pointer<R>(self, ui: &mut Ui, add_body: impl FnOnce(&mut Ui) -> R) -> CollapsingResponse<R> {
        let shown = self.show(ui, add_body);
        pointer(shown.header_response.clone());
        shown
    }
}
