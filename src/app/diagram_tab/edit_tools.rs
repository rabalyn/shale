//! The controls that change a diagram beyond moving it (EXT-343, EXT-344, EXT-346): delete, text, style, insert and connect in the toolbar, and the resize of a selected item. Each
//! control sends one op; the page is read again from the add-on, so what is shown is what is saved.

use super::edit::{Doc, Notice, Typing};
use super::tab::DiagramTab;
use crate::i18n::{tr, tr_args};
use eframe::egui::{self, Color32, Key, Modifiers, Rect, RichText, Ui, Vec2};
use shale_source_protocol::{DisplayItem, EditOp, NewShape, StyleKey};

/// The most height of the field of a text; more lines scroll.
const TEXT_FIELD_HEIGHT: f32 = 96.0;

/// The colours offered for the fill, the line and the text.
const COLOURS: [&str; 8] = ["none", "#ffffff", "#000000", "#dae8fc", "#d5e8d4", "#ffe6cc", "#f8cecc", "#e1d5e7"];
const WIDTHS: [&str; 3] = ["1", "2", "4"];
const SIZES: [&str; 4] = ["10", "12", "16", "24"];
/// The size of an inserted shape, in page units.
const NEW_SIZE: Vec2 = Vec2::new(120.0, 60.0);

/// The text of an item, its lines as they are shown.
fn label(item: &DisplayItem) -> String {
    item.texts.iter().map(|t| t.runs.iter().map(|r| r.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n")
}

/// The rectangle of an item after its corner `corner` (in the order of `resize_corners`) moved by `by`; never smaller than one unit.
pub(super) fn resized(r: Rect, corner: usize, by: Vec2) -> Rect {
    let (left, top) = (corner.is_multiple_of(2), corner < 2);
    let mut out = r;
    if left {
        out.min.x = (r.min.x + by.x).min(r.max.x - 1.0);
    } else {
        out.max.x = (r.max.x + by.x).max(r.min.x + 1.0);
    }
    if top {
        out.min.y = (r.min.y + by.y).min(r.max.y - 1.0);
    } else {
        out.max.y = (r.max.y + by.y).max(r.min.y + 1.0);
    }
    out
}

/// What a control of the toolbar asks for.
enum Ask {
    Delete,
    Type,
    Connect,
    Insert(NewShape),
    Style(StyleKey, Option<&'static str>),
    Typed,
    DropTyped,
}

fn colour_of(value: &str) -> Color32 {
    crate::diagram_canvas::parse_color(value).unwrap_or(Color32::TRANSPARENT)
}

/// One row of swatches of a colour key.
fn swatches(ui: &mut Ui, key: StyleKey, name: &str, ask: &mut Option<Ask>) {
    ui.label(name);
    ui.horizontal(|ui| {
        for value in COLOURS {
            let tip = tr_args("diagram-style-value", &[("name", name), ("value", value)]);
            let text = if value == "none" { "∅" } else { " " };
            let b = ui.add(egui::Button::new(text).fill(colour_of(value)).min_size(Vec2::splat(18.0)));
            b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &tip));
            if b.on_hover_text(&tip).clicked() {
                *ask = Some(Ask::Style(key, Some(value)));
                ui.close();
            }
        }
    });
}

/// One row of numbers of a key.
fn numbers(ui: &mut Ui, key: StyleKey, name: &str, values: &[&'static str], ask: &mut Option<Ask>) {
    ui.label(name);
    ui.horizontal(|ui| {
        for value in values {
            let tip = tr_args("diagram-style-value", &[("name", name), ("value", value)]);
            let b = ui.button(*value);
            b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &tip));
            if b.clicked() {
                *ask = Some(Ask::Style(key, Some(value)));
                ui.close();
            }
        }
    });
}

fn style_menu(ui: &mut Ui, ask: &mut Option<Ask>) {
    ui.menu_button(tr("diagram-style"), |ui| {
        swatches(ui, StyleKey::Fill, &tr("diagram-style-fill"), ask);
        swatches(ui, StyleKey::Stroke, &tr("diagram-style-stroke"), ask);
        swatches(ui, StyleKey::FontColor, &tr("diagram-style-font-colour"), ask);
        numbers(ui, StyleKey::StrokeWidth, &tr("diagram-style-width"), &WIDTHS, ask);
        numbers(ui, StyleKey::FontSize, &tr("diagram-style-font-size"), &SIZES, ask);
        ui.horizontal(|ui| {
            for (text, value) in [(tr("diagram-style-dashed"), "1"), (tr("diagram-style-solid"), "0")] {
                if ui.button(text).clicked() {
                    *ask = Some(Ask::Style(StyleKey::Dashed, Some(value)));
                    ui.close();
                }
            }
        });
    });
}

fn insert_menu(ui: &mut Ui, ask: &mut Option<Ask>) {
    let shapes = [
        (NewShape::Rectangle, tr("diagram-shape-rectangle")),
        (NewShape::Rounded, tr("diagram-shape-rounded")),
        (NewShape::Ellipse, tr("diagram-shape-ellipse")),
        (NewShape::Rhombus, tr("diagram-shape-rhombus")),
        (NewShape::Text, tr("diagram-shape-text")),
    ];
    ui.menu_button(tr("diagram-insert"), |ui| {
        for (shape, name) in shapes {
            if ui.button(name).clicked() {
                *ask = Some(Ask::Insert(shape));
                ui.close();
            }
        }
    });
}

impl DiagramTab {
    /// The item that is selected on the page shown.
    pub(super) fn selected_item(&self) -> Option<&DisplayItem> {
        let id = self.doc.as_ref()?.selected.as_ref()?;
        self.shown()?.page.items.iter().find(|i| i.id == *id)
    }

    pub(super) fn tools_bar(&mut self, ui: &mut Ui) {
        if self.doc.is_none() || self.shown().is_none() {
            return;
        }
        let takes = self.takes_edits();
        let selected = self.selected_item().is_some();
        let connecting = self.doc.as_ref().is_some_and(|d| d.connecting.is_some());
        let mut ask = None;
        ui.add_enabled_ui(takes, |ui| insert_menu(ui, &mut ask));
        let fixed = self.selected_item().map(|i| i.fixed).unwrap_or_default();
        ui.add_enabled_ui(takes && selected, |ui| {
            ui.add_enabled_ui(!fixed.style, |ui| style_menu(ui, &mut ask));
            let tools =
                [(tr("diagram-text"), tr("diagram-text-tip"), true, Ask::Type), (tr("diagram-connect"), tr("diagram-connect-tip"), !fixed.style, Ask::Connect), (tr("diagram-delete"), tr("diagram-delete-tip"), !fixed.removal, Ask::Delete)];
            for (text, tip, open, what) in tools {
                let b = ui.add_enabled(open, egui::Button::new(text));
                b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, open, &tip));
                if b.on_hover_text(&tip).clicked() {
                    ask = Some(what);
                }
            }
        });
        if connecting {
            ui.label(tr("diagram-connect-pick"));
        }
        // (a click on a tool also takes the focus from the field: the text is applied first, then the tool works)
        let mut typed = None;
        self.typing_field(ui, &mut typed);
        if let Some(ask) = typed {
            self.tool(ask);
        }
        if let Some(ask) = ask {
            self.apply_typed();
            self.tool(ask);
        }
    }

    /// The field of the text of an item while it is typed. Leaving the field keeps what was typed, as Ctrl+Enter does; Escape and the button drop it.
    fn typing_field(&mut self, ui: &mut Ui, ask: &mut Option<Ask>) {
        let Some(typing) = self.doc.as_mut().and_then(|d| d.typing.as_mut()) else { return };
        let id = ui.make_persistent_id("diagram-text-field");
        let had = ui.memory(|m| m.has_focus(id));
        // (taken before the field, or Ctrl+Enter would become a new line in it)
        let done = had && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
        let left = had && ui.input(|i| i.key_pressed(Key::Escape));
        // (a long text scrolls: a field as tall as the text would push the buttons below it out of the window)
        let text = egui::TextEdit::multiline(&mut typing.text).id(id).desired_rows(1).desired_width(220.0).hint_text(tr("diagram-text"));
        let field = egui::ScrollArea::vertical().id_salt("diagram-text-scroll").max_height(TEXT_FIELD_HEIGHT).max_width(240.0).show(ui, |ui| ui.add(text)).inner;
        field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, tr("diagram-text-field")));
        if field.changed() {
            typing.refused = None;
        }
        if ui.memory(|m| m.focused().is_none()) && !left && typing.refused.is_none() {
            field.request_focus();
        }
        let apply = ui.button(tr("diagram-text-apply")).clicked();
        if apply {
            typing.refused = None;
        }
        if done || (field.lost_focus() && !left) || apply {
            *ask = Some(Ask::Typed);
        }
        if ui.button(tr("diagram-drop-text")).clicked() || left {
            *ask = Some(Ask::DropTyped);
        }
        if let Some(why) = &typing.refused {
            ui.label(RichText::new(tr_args("diagram-text-refused", &[("why", why.as_str())])).color(crate::theme::palette().link_missing));
        }
    }

    fn tool(&mut self, ask: Ask) {
        match ask {
            Ask::Delete => self.delete_selected(),
            Ask::Type => self.start_typing(),
            Ask::Connect => {
                if self.open_layer().is_some() {
                    if let Some(doc) = self.doc.as_mut() {
                        doc.connecting = doc.selected.clone();
                    }
                }
            }
            Ask::Insert(shape) => self.insert(shape),
            Ask::Style(key, value) => {
                if let Some(id) = self.selected_item().map(|i| i.id.clone()) {
                    self.apply(vec![EditOp::SetStyle { ids: vec![id], key, value: value.map(str::to_string) }]);
                }
            }
            Ask::Typed => self.apply_typed(),
            Ask::DropTyped => {
                if let Some(doc) = self.doc.as_mut() {
                    doc.typing = None;
                }
            }
        }
    }

    pub(super) fn start_typing(&mut self) {
        let Some((id, text, fixed)) = self.selected_item().map(|i| (i.id.clone(), label(i), i.fixed.text)) else { return };
        if fixed {
            self.tell(tr("diagram-text-fixed"));
            return;
        }
        let Some(page) = self.current.clone() else { return };
        // (a text that is in the field already is kept: it becomes a change, or stays when it was refused)
        self.apply_typed();
        let takes = self.takes_edits();
        if let Some(doc) = self.doc.as_mut().filter(|d| takes && d.typing.is_none()) {
            doc.typing = Some(Typing { page, id, original: Some(text.clone()), text, refused: None });
        }
    }

    /// Says why something is not done.
    fn tell(&mut self, why: String) {
        if let Some(doc) = self.doc.as_mut() {
            doc.notices.push(Notice::Told(why));
        }
    }

    /// The layer of the page shown that a new item goes to: the first that is seen and not locked. Without one the person is told.
    fn open_layer(&mut self) -> Option<String> {
        let found = self.shown()?.page.layers.iter().find(|l| l.visible && !l.locked).map(|l| l.id.clone());
        if found.is_none() {
            self.tell(tr("diagram-no-layer"));
        }
        found
    }

    pub(super) fn delete_selected(&mut self) {
        let Some((id, fixed)) = self.selected_item().map(|i| (i.id.clone(), i.fixed.removal)) else { return };
        if !self.takes_edits() {
            return;
        }
        if fixed {
            self.tell(tr("diagram-item-locked"));
            return;
        }
        if let Some(doc) = self.doc.as_mut() {
            doc.selected = None;
            doc.connecting = None;
            // (a text typed for another item, which stays when it was refused, is not dropped with this one)
            if doc.typing.as_ref().is_some_and(|t| t.id == id && Some(&t.page) == self.current.as_ref()) {
                doc.typing = None;
            }
        }
        self.apply(vec![EditOp::Delete { ids: vec![id] }]);
    }

    /// A new plain shape in the middle of what is seen, and selected.
    fn insert(&mut self, shape: NewShape) {
        let middle = self.camera.view(self.canvas).to_world(self.canvas.center()) - NEW_SIZE * 0.5;
        if !self.takes_edits() {
            return;
        }
        let Some(layer) = self.open_layer() else { return };
        let id = self.new_id();
        if let Some(doc) = self.doc.as_mut() {
            doc.selected = Some(id.clone());
        }
        let (x, y) = (f64::from(middle.x.round()), f64::from(middle.y.round()));
        // (a text shape without a text would not be seen)
        let text = if shape == NewShape::Text { tr("diagram-shape-text") } else { String::new() };
        self.apply(vec![EditOp::Insert { id, shape, x, y, width: f64::from(NEW_SIZE.x), height: f64::from(NEW_SIZE.y), text, layer: Some(layer) }]);
    }

    /// An id no item of the file has: the host gives the ids (EXT-350), made from the time and a count.
    pub(super) fn new_id(&mut self) -> String {
        let n = self.doc.as_mut().map_or(0, Doc::next_number);
        let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        format!("shale-{time:x}-{n}")
    }

    /// The click that ends a connection: from the item picked before to the one at `to`.
    pub(super) fn connect_to(&mut self, target: Option<String>) {
        let Some(source) = self.doc.as_mut().and_then(|d| d.connecting.take()) else { return };
        let Some(target) = target.filter(|t| *t != source) else { return };
        let Some(layer) = self.open_layer() else { return };
        let id = self.new_id();
        self.apply(vec![EditOp::Connect { id, source, target, layer: Some(layer) }]);
    }

    /// Delete removes the selected item, Escape leaves a connection that was started.
    pub(super) fn tool_keys(&mut self, ui: &Ui) {
        if self.doc.as_ref().is_none_or(|d| d.typing.is_some()) {
            return;
        }
        let (delete, leave) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Delete) || i.consume_key(Modifiers::NONE, Key::Backspace), i.consume_key(Modifiers::NONE, Key::Escape)));
        if leave {
            if let Some(doc) = self.doc.as_mut() {
                doc.connecting = None;
            }
        }
        if delete {
            self.delete_selected();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Pos2;

    // spec: EXT-346
    #[test]
    fn ext_346_a_corner_moves_its_two_sides_and_the_box_never_turns_inside_out() {
        let r = Rect::from_min_max(Pos2::new(10.0, 10.0), Pos2::new(50.0, 40.0));
        let at = |c, x, y| resized(r, c, Vec2::new(x, y));
        assert_eq!(at(0, -5.0, -5.0), Rect::from_min_max(Pos2::new(5.0, 5.0), Pos2::new(50.0, 40.0)));
        assert_eq!(at(1, 5.0, -5.0), Rect::from_min_max(Pos2::new(10.0, 5.0), Pos2::new(55.0, 40.0)));
        assert_eq!(at(2, -5.0, 5.0), Rect::from_min_max(Pos2::new(5.0, 10.0), Pos2::new(50.0, 45.0)));
        assert_eq!(at(3, 5.0, 5.0), Rect::from_min_max(Pos2::new(10.0, 10.0), Pos2::new(55.0, 45.0)));
        assert_eq!(at(3, -100.0, -100.0).size(), Vec2::splat(1.0));
        assert_eq!(at(0, 100.0, 100.0).size(), Vec2::splat(1.0));
    }
}
