//! The style panel at the left of the editor. The document says which parts it has for the selected item (or the item the current
//! tool would make) and their values; the panel answers with the changes that were clicked.

use super::{keys, text, Document, Tool};
use crate::clickable::ComboBoxPointer;
use crate::diagram_canvas::{blocker, canvas_background, canvas_ink, dark_variant, panel_frame, parse_color, HEADS, STROKE_STYLES};
use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Id, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2};
use std::ops::RangeInclusive;

pub const STROKE_COLORS: [&str; 6] = ["#1e1e1e", "#e03131", "#2f9e44", "#1971c2", "#f08c00", "#9c36b5"];
pub const BG_COLORS: [&str; 6] = ["transparent", "#ffc9c9", "#b2f2bb", "#a5d8ff", "#ffec99", "#eebefa"];

/// The values of the panel: what an item looks like, and what the next new one will.
#[derive(Clone, PartialEq)]
pub struct Style {
    pub stroke: String,
    pub background: String,
    pub fill: String,
    pub width: f64,
    pub stroke_style: String,
    pub roughness: f64,
    pub opacity: f64,
    pub font_size: f64,
    /// font id: 1 hand-drawn, 2 normal, 3 code
    pub font_family: u64,
    pub text_color: String,
    pub label_bg: String,
    pub start_head: Option<String>,
    pub end_head: Option<String>,
    pub round: bool,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            stroke: "#1e1e1e".into(),
            background: "transparent".into(),
            fill: "hachure".into(),
            width: 2.0,
            stroke_style: "solid".into(),
            roughness: 1.0,
            opacity: 100.0,
            font_size: 20.0,
            font_family: 1,
            text_color: "#1e1e1e".into(),
            label_bg: "transparent".into(),
            start_head: None,
            end_head: Some("arrow".into()),
            round: true,
        }
    }
}

impl Style {
    /// Take the changes over as the look of the next new items.
    fn remember(&mut self, changes: &[Change]) {
        for c in changes {
            match c {
                Change::Stroke(v) => self.stroke = v.clone(),
                Change::Bg(v) => self.background = v.clone(),
                Change::Fill(v) => self.fill = v.clone(),
                Change::Width(v) => self.width = *v,
                Change::StrokeStyle(v) => self.stroke_style = v.clone(),
                Change::Rough(v) => self.roughness = *v,
                Change::Opacity(v) => self.opacity = *v,
                Change::Round(v) => self.round = *v,
                Change::Font(v) => self.font_family = *v,
                Change::FontSize(v) => self.font_size = *v,
                Change::TextColor(v) => self.text_color = v.clone(),
                Change::LabelBg(v) => self.label_bg = v.clone(),
                Change::Align(_) => {}
                Change::StartHead(v) => self.start_head = v.clone(),
                Change::EndHead(v) => self.end_head = v.clone(),
            }
        }
    }
}

/// One click in the panel.
pub enum Change {
    Stroke(String),
    Bg(String),
    Fill(String),
    Width(f64),
    StrokeStyle(String),
    Rough(f64),
    Opacity(f64),
    Round(bool),
    Font(u64),
    FontSize(f64),
    TextColor(String),
    LabelBg(String),
    Align(&'static str),
    StartHead(Option<String>),
    EndHead(Option<String>),
}

/// Which parts the file stores for the item the panel is about, and their values.
pub struct PanelState {
    /// the first selected item
    pub item: Option<String>,
    /// stroke colour, width, pattern and sloppiness
    pub outline: bool,
    /// background and how it is filled
    pub fill: bool,
    /// sharp or round corners
    pub corners: bool,
    /// the ends of a line
    pub line_ends: bool,
    /// whether the line is attached to an item
    pub attached: bool,
    /// the item is a text of its own
    pub free_text: bool,
    /// the item takes a label
    pub labelable: bool,
    /// the item takes a label and has none yet
    pub label_missing: bool,
    pub values: Style,
    /// "left", "center" or "right"
    pub align: String,
}

enum Act {
    Back,
    Front,
    Duplicate,
    Remove,
    Label,
}

/// The keyboard of the panel (DRAW-073).
#[derive(Default)]
pub struct Keyboard {
    /// "Style…" was chosen: the first control takes it when the panel is drawn next
    pub(super) asked: bool,
    /// the control that had it when the panel was last drawn
    at: Option<Id>,
    /// a button took the panel away: the canvas gets it
    to_canvas: bool,
}

impl Keyboard {
    /// Whether a control of the panel has it.
    pub(super) fn has(&self) -> bool {
        self.at.is_some()
    }
}

/// At the start of a frame: the canvas gets the keyboard after a button took the panel away, and after an Esc in the panel, which
/// egui has answered by giving it to nobody. An open list takes its Esc itself (UX-004). Returns whether something else than the
/// canvas has the keyboard.
pub(super) fn keys_to_canvas<D: Document>(doc: &mut D, ui: &mut Ui, resp: &egui::Response) -> bool {
    let menu_open = doc.editor().menu.is_some() || doc.editor().connect.is_some();
    let here = !doc.editor().keys_elsewhere;
    let state = &mut doc.editor_mut().panel_keys;
    let removed = std::mem::take(&mut state.to_canvas);
    let left = here && state.has() && !menu_open && ui.memory(|m| m.focused()).is_none() && !keys::covered(ui.ctx()) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    if removed || left {
        resp.request_focus();
    }
    keys::elsewhere(ui, resp.id)
}

/// A slider that writes nothing unless the person changes it. egui would round a value off its steps when it only shows it, and
/// would set the shown text again when the keyboard leaves.
fn slider(value: &mut f64, range: RangeInclusive<f64>, step: f64) -> egui::Slider<'_> {
    let now = value.to_string();
    let slider = egui::Slider::new(value, range).step_by(step).clamping(egui::SliderClamping::Edits);
    slider.custom_formatter(|n, _| n.to_string()).custom_parser(move |typed| if typed == now { None } else { typed.trim().parse().ok() })
}

/// The face of one of the three fonts of the panel: 1 hand-drawn, 2 normal, 3 code.
fn font_for(family: u64, size: f32) -> FontId {
    match family {
        2 => FontId::proportional(size),
        3 => FontId::monospace(size),
        _ => FontId::new(size, FontFamily::Name(crate::theme::HAND_FONT.into())),
    }
}

/// What one frame of the panel draws with and collects.
struct Panel {
    dark: bool,
    rects: Vec<(String, Rect)>,
    changes: Vec<Change>,
    action: Option<Act>,
    /// the next control takes the keyboard
    take: bool,
    /// the control that had the keyboard in the frame before, and the one that has it now
    had: Option<Id>,
    has: Option<Id>,
}

impl Panel {
    /// Every control goes through here, in the order they stand.
    fn rec(&mut self, key: String, resp: egui::Response) -> egui::Response {
        if std::mem::take(&mut self.take) {
            resp.request_focus();
            resp.ctx.request_repaint();
        }
        if resp.has_focus() {
            // only when it is new, so that the panel can still be scrolled by hand
            if self.had != Some(resp.id) {
                resp.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
            }
            self.has = Some(resp.id);
        }
        self.rects.push((key, resp.rect));
        resp
    }

    fn label(&self, ui: &mut Ui, t: &str) {
        ui.label(egui::RichText::new(t).color(ui.visuals().text_color()));
    }

    fn swatches(&mut self, ui: &mut Ui, colors: &[&str], current: &str, key: &str) -> Option<String> {
        let mut picked = None;
        ui.horizontal(|ui| {
            for c in colors {
                let (sr, sresp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
                let sresp = crate::clickable::pointer(sresp);
                // a sample of the canvas with the colour on it, so it looks as it will there (DRAW-052)
                ui.painter().rect_filled(sr.shrink(1.0), CornerRadius::same(5), canvas_background(self.dark));
                match parse_color(c).map(|c| if self.dark { dark_variant(c) } else { c }) {
                    Some(col) => {
                        ui.painter().rect_filled(sr.shrink(4.0), CornerRadius::same(3), col);
                    }
                    None => {
                        ui.painter().rect_stroke(sr.shrink(4.0), CornerRadius::same(3), Stroke::new(1.0, canvas_ink(self.dark)), StrokeKind::Inside);
                        ui.painter().line_segment([sr.shrink(6.0).left_bottom(), sr.shrink(6.0).right_top()], Stroke::new(1.0, Color32::from_rgb(220, 80, 80)));
                    }
                }
                if current.eq_ignore_ascii_case(c) {
                    ui.painter().rect_stroke(sr, CornerRadius::same(6), Stroke::new(1.5, ui.visuals().selection.stroke.color), StrokeKind::Inside);
                }
                crate::clickable::focus_ring(ui, &sresp);
                if self.rec(format!("{key}:{c}"), sresp.on_hover_text(*c)).clicked() {
                    picked = Some(c.to_string());
                }
            }
        });
        picked
    }

    fn outline_and_fill(&mut self, ui: &mut Ui, s: &PanelState) {
        let v = &s.values;
        if s.outline {
            self.label(ui, "Stroke color");
            if let Some(c) = self.swatches(ui, &STROKE_COLORS, &v.stroke, "stroke") {
                self.changes.push(Change::Stroke(c));
            }
        }
        if s.fill {
            self.label(ui, "Shape background");
            if let Some(c) = self.swatches(ui, &BG_COLORS, &v.background, "bg") {
                self.changes.push(Change::Bg(c));
            }
            self.label(ui, "Fill");
            ui.horizontal(|ui| {
                for (value, t) in [("hachure", "Hatch"), ("cross-hatch", "Cross"), ("solid", "Solid")] {
                    if self.rec(format!("fill:{t}"), ui.selectable_label(v.fill == value, t)).clicked() {
                        self.changes.push(Change::Fill(value.into()));
                    }
                }
            });
        }
    }

    fn stroke(&mut self, ui: &mut Ui, v: &Style) {
        self.label(ui, "Stroke width");
        ui.horizontal(|ui| {
            for (value, t) in [(1.0, "Thin"), (2.0, "Bold"), (4.0, "Extra")] {
                if self.rec(format!("width:{t}"), ui.selectable_label((v.width - value).abs() < 0.01, t)).clicked() {
                    self.changes.push(Change::Width(value));
                }
            }
        });
        let mut w = v.width;
        if self.rec("width-slider".into(), ui.add(slider(&mut w, 0.5..=12.0, 0.5).suffix(" px"))).changed() {
            self.changes.push(Change::Width(w));
        }
        self.label(ui, "Outline pattern");
        let combo = egui::ComboBox::from_id_salt("stroke-style").width(200.0).selected_text(STROKE_STYLES.iter().find(|s| s.0 == v.stroke_style).map(|s| s.1).unwrap_or("Solid")).show_pointer(ui, |ui| {
            for (value, t) in STROKE_STYLES {
                if self.rec(format!("pattern:{t}"), ui.selectable_label(v.stroke_style == value, t)).clicked() {
                    self.changes.push(Change::StrokeStyle(value.into()));
                }
            }
        });
        self.rec("pattern".into(), combo.response);
        self.label(ui, "Sloppiness");
        ui.horizontal(|ui| {
            for (value, t) in [(0.0, "Neat"), (1.0, "Sketchy"), (2.0, "Wobbly")] {
                if self.rec(format!("rough:{t}"), ui.selectable_label((v.roughness - value).abs() < 0.1, t)).clicked() {
                    self.changes.push(Change::Rough(value));
                }
            }
        });
    }

    fn corners_and_ends(&mut self, ui: &mut Ui, s: &PanelState) {
        let v = &s.values;
        if s.corners {
            self.label(ui, "Corners");
            ui.horizontal(|ui| {
                if self.rec("corners:Sharp".into(), ui.selectable_label(!v.round, "Sharp")).clicked() {
                    self.changes.push(Change::Round(false));
                }
                if self.rec("corners:Round".into(), ui.selectable_label(v.round, "Round")).clicked() {
                    self.changes.push(Change::Round(true));
                }
            });
        }
        if s.line_ends {
            self.label(ui, "Line start");
            self.head_combo(ui, "start-head", &v.start_head, Change::StartHead);
            self.label(ui, "Line end");
            self.head_combo(ui, "end-head", &v.end_head, Change::EndHead);
            if s.attached {
                self.label(ui, "Attached to shapes: moves with them. Drag an end to re-attach it.");
            }
        }
    }

    fn head_combo(&mut self, ui: &mut Ui, salt: &str, cur: &Option<String>, change: fn(Option<String>) -> Change) {
        let shown = HEADS.iter().find(|h| h.0 == cur.as_deref()).map(|h| h.1).unwrap_or("None");
        let combo = egui::ComboBox::from_id_salt(salt).width(200.0).selected_text(shown).show_pointer(ui, |ui| {
            for (v, t) in HEADS {
                if self.rec(format!("{salt}:{t}"), ui.selectable_label(cur.as_deref() == v, t)).clicked() {
                    self.changes.push(change(v.map(|s| s.to_string())));
                }
            }
        });
        self.rec(salt.to_string(), combo.response);
    }

    fn text(&mut self, ui: &mut Ui, s: &PanelState) {
        let v = &s.values;
        ui.separator();
        self.label(ui, if s.free_text { "Text" } else { "Label" });
        if s.label_missing {
            self.label(ui, "Double-click it (or press Enter) to type a label");
        }
        self.label(ui, "Font");
        ui.horizontal(|ui| {
            for (value, t) in [(1u64, "Hand-drawn"), (2, "Normal"), (3, "Code")] {
                let rt = egui::RichText::new(t).font(font_for(value, 13.0));
                if self.rec(format!("font:{t}"), ui.selectable_label(v.font_family == value, rt)).clicked() {
                    self.changes.push(Change::Font(value));
                }
            }
        });
        self.label(ui, "Font size");
        ui.horizontal(|ui| {
            for (value, t) in [(16.0, "S"), (20.0, "M"), (28.0, "L"), (36.0, "XL")] {
                if self.rec(format!("size:{t}"), ui.selectable_label((v.font_size - value).abs() < 0.5, t)).clicked() {
                    self.changes.push(Change::FontSize(value));
                }
            }
        });
        self.label(ui, "Text color");
        if let Some(c) = self.swatches(ui, &STROKE_COLORS, &v.text_color, "textcolor") {
            self.changes.push(Change::TextColor(c));
        }
        self.label(ui, if s.free_text { "Text background" } else { "Label background" });
        if let Some(c) = self.swatches(ui, &BG_COLORS, &v.label_bg, "labelbg") {
            self.changes.push(Change::LabelBg(c));
        }
        self.label(ui, "Align");
        ui.horizontal(|ui| {
            for (value, t) in [("left", "Left"), ("center", "Center"), ("right", "Right")] {
                if self.rec(format!("align:{t}"), ui.selectable_label(s.align == value, t)).clicked() {
                    self.changes.push(Change::Align(value));
                }
            }
        });
    }

    fn actions(&mut self, ui: &mut Ui, can_label: bool) {
        self.label(ui, "Actions");
        ui.horizontal_wrapped(|ui| {
            if self.rec("action:To back".into(), ui.small_button("To back")).clicked() {
                self.action = Some(Act::Back);
            }
            if self.rec("action:To front".into(), ui.small_button("To front")).clicked() {
                self.action = Some(Act::Front);
            }
            if self.rec("action:Duplicate".into(), ui.small_button("Duplicate")).on_hover_text("Ctrl+D").clicked() {
                self.action = Some(Act::Duplicate);
            }
            if self.rec("action:Remove".into(), ui.small_button("Remove")).on_hover_text("Delete key").clicked() {
                self.action = Some(Act::Remove);
            }
            if can_label && self.rec("action:Edit label".into(), ui.small_button("Edit label")).on_hover_text("Double-click the shape, line or arrow").clicked() {
                self.action = Some(Act::Label);
            }
        });
    }
}

pub(super) fn properties<D: Document>(doc: &mut D, ui: &mut Ui, canvas: Rect, dark: bool) {
    // asked and not drawn: forgotten
    let take = std::mem::take(&mut doc.editor_mut().panel_keys.asked);
    let ed = doc.editor();
    let makes_items = matches!(ed.tool, Tool::Rectangle | Tool::Diamond | Tool::Ellipse | Tool::Arrow | Tool::Line | Tool::Draw | Tool::Text);
    if (ed.selection.is_empty() && !makes_items) || ed.editing_text.is_some() {
        let ed = doc.editor_mut();
        ed.props_rect = None;
        ed.panel_keys.at = None;
        return;
    }
    let selected = !ed.selection.is_empty();
    let previous = ed.props_rect;
    let had = ed.panel_keys.at;
    let state = doc.panel();
    let mut panel = Panel { dark, rects: Vec::new(), changes: Vec::new(), action: None, take, had, has: None };
    // below the toolbar and above the bottom bars, however many rows they take (DRAW-048)
    let sizes = doc.editor().bar_sizes;
    let top = canvas.min.y + (sizes.tools.y + 20.0).max(72.0);
    let bottom = canvas.max.y - (super::bars::bottom_room(canvas, sizes.zoom, sizes.arrange) + 8.0).max(78.0);
    let r = Rect::from_min_size(Pos2::new(canvas.min.x + 10.0, top), Vec2::new(236.0, (bottom - top).max(120.0)));
    // Stop clicks on the panel from reaching the canvas. This has to be registered BEFORE the
    // panel's own buttons (egui gives a click to the widget added last), so it uses the
    // panel's size from the previous frame.
    if let Some(prev) = previous {
        blocker(ui, prev, "props-block");
    }
    // an id of its own, so that the controls keep theirs, and the keyboard, whatever is drawn before the panel
    let id = ui.scope_id().with("style-panel-ui");
    let mut child = ui.new_child(UiBuilder::new().max_rect(r).scope_id(id));
    let inner = panel_frame(child.visuals()).show(&mut child, |ui| {
        ui.set_width(220.0);
        egui::ScrollArea::vertical().id_salt("style-panel").max_height(r.height() - 16.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            panel.outline_and_fill(ui, &state);
            if state.outline {
                panel.stroke(ui, &state.values);
            }
            panel.corners_and_ends(ui, &state);
            if state.labelable || state.free_text {
                panel.text(ui, &state);
            }
            ui.separator();
            panel.label(ui, "Opacity");
            let mut o = state.values.opacity;
            if panel.rec("opacity-slider".into(), ui.add(slider(&mut o, 0.0..=100.0, 10.0))).changed() {
                panel.changes.push(Change::Opacity(o));
            }
            if selected {
                panel.actions(ui, state.labelable && state.item.is_some());
            }
        });
    });
    let ed = doc.editor_mut();
    ed.props_rect = Some(inner.response.rect);
    ed.panel_keys.at = panel.has;
    ed.ui_rects.extend(panel.rects);
    if !panel.changes.is_empty() {
        ed.style.remember(&panel.changes);
        doc.apply(panel.changes);
    }
    match panel.action {
        Some(Act::Back) => doc.reorder_selection(false),
        Some(Act::Front) => doc.reorder_selection(true),
        Some(Act::Duplicate) => doc.duplicate_selection(),
        Some(Act::Remove) => {
            doc.delete_selection();
            doc.editor_mut().panel_keys.to_canvas = true;
            ui.ctx().request_repaint();
        }
        Some(Act::Label) => {
            if let Some(id) = &state.item {
                doc.edit_label(id);
            }
            // the canvas has the keyboard when the box closes
            let ed = doc.editor_mut();
            if let Some(typed) = ed.editing_text.as_deref().map(text::box_id) {
                ed.ring.typing_in(typed);
            }
        }
        None => {}
    }
}
