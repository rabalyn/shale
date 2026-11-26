//! The window of the formula builder (EDIT-147): the TeX field, the live preview, the inline/display
//! toggle, the structure buttons, the palettes in tabs, and Insert as LaTeX, Insert as SVG and Cancel.
//! The preview and the tiles are drawn by the math engine itself (`math::typeset`, `math::paint`).

use super::palettes::{self, Tab};
use super::structures::{self, Structure, STRUCTURES};
use super::{FormulaBuilder, How, Outcome};
use crate::math::{self, paint};
use eframe::egui::{self, Context, Id, Key, Modifiers, Pos2, Role, Sense, Ui, Vec2, WidgetInfo};

/// The em of the preview, in points.
const PREVIEW_SIZE: f32 = 30.0;
/// The em of a structure button's picture, in points.
const STRUCTURE_SIZE: f32 = 15.0;
const TILE: Vec2 = Vec2::new(38.0, 30.0);
const STRUCTURE_TILE: Vec2 = Vec2::new(76.0, 34.0);
/// The height of the preview's frame.
const PREVIEW_HEIGHT: f32 = 96.0;

/// The id of the TeX field, so that the palettes and Tab can reach its cursor.
fn field_id() -> Id {
    Id::unique("formula-builder-tex")
}

/// The cursor or selection of the TeX field, in chars (the end of `text` when it has none yet).
fn field_selection(ctx: &Context, text: &str) -> std::ops::Range<usize> {
    let end = text.chars().count();
    let range = egui::text_edit::TextEditState::load(ctx, field_id()).and_then(|s| s.cursor.char_range());
    match range {
        Some(r) => {
            let (p, q) = (r.primary.index.0, r.secondary.index.0);
            let (a, b) = (p.min(q), p.max(q));
            a.min(end)..b.min(end)
        }
        None => end..end,
    }
}

/// Select `r` (chars) in the TeX field.
fn select_in_field(ctx: &Context, r: std::ops::Range<usize>) {
    let mut st = egui::text_edit::TextEditState::load(ctx, field_id()).unwrap_or_default();
    st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(r.start), egui::text::CCursor::new(r.end))));
    st.store(ctx, field_id());
}

/// What the dialog's closures share.
struct State<'a> {
    b: &'a mut FormulaBuilder,
    out: Outcome,
}

impl FormulaBuilder {
    /// Put a snippet of TeX into the field in place of the selection and take the keyboard back (EDIT-147, EDIT-148).
    pub fn put(&mut self, ctx: &Context, snippet: &str) {
        let end = self.tex.chars().count();
        let sel = self.sel.clone().map_or(end..end, |r| r.start.min(end)..r.end.min(end));
        let done = structures::insert_snippet(&self.tex, sel, snippet);
        self.tex = done.text;
        self.sel = Some(done.select.clone());
        select_in_field(ctx, done.select);
        ctx.memory_mut(|m| m.request_focus(field_id()));
        self.error = None;
    }

    /// Tab and Shift+Tab in the field: select the next or previous placeholder (EDIT-148). A key with none left in its
    /// direction moves the focus as usual.
    fn walk_placeholders(&mut self, ui: &Ui) {
        let ctx = ui.ctx();
        if !ctx.memory(|m| m.has_focus(field_id())) {
            return;
        }
        let Some(shift) = ui.input(|i| i.key_pressed(Key::Tab).then_some(i.modifiers.shift)) else { return };
        let sel = field_selection(ctx, &self.tex);
        ui.input_mut(|i| i.consume_key(if shift { Modifiers::SHIFT } else { Modifiers::NONE }, Key::Tab));
        match structures::next_placeholder(&self.tex, sel, !shift) {
            Some(next) => select_in_field(ctx, next),
            // none left that way: the focus moves on as in any dialog (the field keeps Tab, so it is done here)
            None => ctx.memory_mut(|m| m.move_focus(if shift { egui::FocusDirection::Previous } else { egui::FocusDirection::Next })),
        }
    }

    pub fn show(&mut self, ctx: &Context) -> Outcome {
        let mut st = State { b: self, out: Outcome::Keep };
        let resp = crate::dialog::Dialog::new("formula-builder", "Formula builder").width(640.0).show_with_footer(ctx, &mut st, |ui, st| st.b.content(ui), |ui, st| st.b.footer(ui, &mut st.out));
        match st.out {
            Outcome::Keep if std::mem::take(&mut st.b.show_uses) => Outcome::ShowUses,
            Outcome::Keep if resp.should_close() => Outcome::Close,
            out => out,
        }
    }

    /// "N uses in M notes" for a formula SVG, a button that opens the peek on the first use (EDIT-152); "Not used yet" is
    /// only text.
    fn used_in(&mut self, ui: &mut Ui) {
        let Some(used) = &self.used else { return };
        let label = used.label();
        if used.count() == 0 {
            crate::theme::hint(ui, label);
        } else if crate::clickable::pointer(ui.link(label)).on_hover_text("Show where it is used").clicked() {
            self.show_uses = true;
        }
        ui.add_space(2.0);
    }

    fn content(&mut self, ui: &mut Ui) {
        self.used_in(ui);
        ui.label("TeX");
        self.walk_placeholders(ui);
        let field = ui.add(egui::TextEdit::multiline(&mut self.tex).id(field_id()).hint_text("E = mc^2").code_editor().lock_focus(true).desired_rows(3).desired_width(f32::INFINITY));
        if std::mem::take(&mut self.focus) {
            field.request_focus();
        }
        if field.has_focus() {
            self.sel = Some(field_selection(ui.ctx(), &self.tex));
        }
        if field.changed() {
            self.error = None;
        }
        if let Some(p) = super::problem(&self.tex) {
            crate::theme::problem(ui, p);
        }
        ui.add_space(2.0);
        self.preview(ui);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.display, false, "Inline");
            ui.selectable_value(&mut self.display, true, "Display");
            crate::theme::hint(ui, if self.display { "On lines of its own, $$…$$" } else { "In the line of text, $…$" });
        });
        self.structure_buttons(ui);
        self.palette(ui);
    }

    /// The preview (EDIT-147): the formula typeset and painted as the editor does, or why it cannot be.
    fn preview(&self, ui: &mut Ui) {
        let tex = self.tex.trim();
        let typeset = (!tex.is_empty()).then(|| math::typeset(tex, PREVIEW_SIZE, self.display));
        // a half-filled formula is shown with its placeholders as boxes, so that its shape can be seen
        let draft = match &typeset {
            Some(Err(_)) if tex.contains(math::parse::PLACEHOLDER) => math::typeset(&tex.replace(math::parse::PLACEHOLDER, "\\square "), PREVIEW_SIZE, self.display).ok(),
            _ => None,
        };
        let color = ui.visuals().text_color();
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_height(PREVIEW_HEIGHT);
            ui.set_width(ui.available_width());
            egui::ScrollArea::horizontal().id_salt("formula-preview").show(ui, |ui| {
                let shown = match &typeset {
                    Some(Ok(f)) => Some(f.clone()),
                    _ => draft,
                };
                match shown {
                    Some(f) => {
                        let size = paint::size(&f);
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(size.x.max(ui.available_width()), size.y.max(PREVIEW_HEIGHT - 20.0)), Sense::focusable_noninteractive());
                        resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, "Preview"));
                        let origin = Pos2::new(rect.center().x - size.x / 2.0, rect.center().y - size.y / 2.0 + f.layout.ascent);
                        paint::paint(ui.painter(), &f, origin, color);
                    }
                    None if tex.is_empty() => {
                        crate::theme::hint(ui, "The formula appears here.");
                    }
                    None => {}
                }
            });
        });
        if let Some(Err(why)) = &typeset {
            let text = format!("Shale cannot render this: {why}");
            if tex.contains(math::parse::PLACEHOLDER) {
                crate::theme::hint(ui, text);
            } else {
                crate::theme::problem(ui, text);
            }
        }
    }

    fn structure_buttons(&mut self, ui: &mut Ui) {
        crate::theme::section(ui, "Structures");
        let mut chosen: Option<&'static Structure> = None;
        ui.horizontal_wrapped(|ui| {
            for s in STRUCTURES {
                if tile(ui, STRUCTURE_TILE, s.name, &s.picture(), STRUCTURE_SIZE) {
                    chosen = Some(s);
                }
            }
        });
        if let Some(s) = chosen {
            self.put(ui.ctx(), s.snippet);
        }
        crate::theme::hint(ui, "Tab and Shift+Tab go to the next and the previous □ to fill.");
    }

    fn palette(&mut self, ui: &mut Ui) {
        crate::theme::section(ui, "Symbols");
        ui.horizontal(|ui| {
            for t in Tab::ALL {
                if ui.selectable_label(self.tab == t, t.title()).clicked() {
                    self.tab = t;
                }
            }
        });
        let mut chosen: Option<String> = None;
        egui::ScrollArea::vertical().id_salt("formula-palette").max_height(150.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for e in palettes::of_tab(self.tab) {
                    if tile(ui, TILE, &e.tex, &e.tex, palettes::TILE_SIZE) {
                        chosen = Some(e.tex.clone());
                    }
                }
            });
        });
        if let Some(tex) = chosen {
            self.put(ui.ctx(), &tex);
        }
    }

    fn footer(&mut self, ui: &mut Ui, out: &mut Outcome) {
        let renderable = self.renderable();
        let key = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
        if let Some(e) = &self.error {
            crate::theme::problem(ui, e.clone());
        } else if self.place.svg_file().is_some() && self.place.svg().is_some_and(|(_, s)| s.tex != self.tex.trim()) {
            crate::theme::hint(ui, "Insert as SVG rewrites the file: every note that embeds it shows the new formula.");
        } else if !self.tex.trim().is_empty() && !renderable && super::problem(&self.tex).is_none() {
            crate::theme::hint(ui, "Written as LaTeX only: Shale cannot render this, but the LaTeX export may still handle it.");
        }
        let default = self.default_insert();
        ui.horizontal(|ui| {
            for (how, label) in [(How::Latex, "Insert as LaTeX"), (How::Svg, "Insert as SVG")] {
                let allowed = self.allowed(how);
                let mut b = egui::Button::new(label);
                if default == Some(how) {
                    b = b.fill(ui.visuals().selection.bg_fill);
                }
                let mut r = ui.add_enabled(allowed, b);
                if how == How::Svg && !allowed && !self.tex.trim().is_empty() {
                    r = r.on_disabled_hover_text("Shale can only write a formula SVG for a formula it can render.");
                }
                if (r.clicked() || (key && default == Some(how))) && allowed {
                    *out = Outcome::Insert(self.request(how));
                }
            }
            if ui.button("Cancel").clicked() {
                *out = Outcome::Close;
            }
        });
    }
}

/// A button drawn by the engine: `picture` (TeX) typeset at `size` in the middle of a tile of `tile_size`, named `label`
/// for the accessibility tree and the tooltip. A picture that does not typeset is shown as its label.
fn tile(ui: &mut Ui, tile_size: Vec2, label: &str, picture: &str, size: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(tile_size, Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, 4.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    ui.painter().rect_stroke(rect, 4.0, ui.visuals().widgets.inactive.bg_stroke, egui::StrokeKind::Inside);
    let color = ui.visuals().text_color();
    match math::typeset(picture, size, false) {
        Ok(f) => {
            let s = paint::size(&f);
            paint::paint(ui.painter(), &f, Pos2::new(rect.center().x - s.x / 2.0, rect.center().y - s.y / 2.0 + f.layout.ascent), color);
        }
        Err(_) => {
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(11.0), color);
        }
    }
    resp.on_hover_text(label).clicked()
}
