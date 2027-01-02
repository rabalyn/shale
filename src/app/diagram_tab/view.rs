//! What a diagram tab draws (EXT-378, EXT-379, EXT-383): the spinner with Cancel while the file opens, the sentence with "Try again" when it did not, the note when no add-on opens the
//! file, and, for an open diagram, the toolbar (pages, zoom, layers, the add-on's notes, "Open in …", reload) over the canvas. The canvas pans, zooms and fits through
//! `diagram_canvas` as the Excalidraw view does, paints only what is visible through `diagram::paint_page`, and shows the tooltip and the link of the item under the pointer. Changes are
//! asked for in `edit_view`; nothing here writes a file.

use super::tab::{DiagramTab, Env, Out, Stage};
use crate::diagram::{hit_test, paint_page, Look, PageView};
use crate::diagram_canvas::canvas_background;
use crate::extension::diagram::Unavailable;
use crate::i18n::{tr, tr_args};
use crate::theme;
use eframe::egui::{self, CornerRadius, Key, Modifiers, Response, RichText, Sense, Ui, Vec2};
use shale_source_protocol::Picture;
use std::collections::HashSet;

/// Up to this many pages are shown as tabs, more as a menu.
const MAX_PAGE_TABS: usize = 6;

/// The most height of a menu of the toolbar before it scrolls.
const MENU_HEIGHT: f32 = 320.0;

/// The longest name of a page or layer in the toolbar, in characters.
const MAX_NAME_CHARS: usize = 32;

/// The most characters of a tooltip or link in the hover text.
const MAX_HOVER_CHARS: usize = 300;

/// The most characters of one note of the add-on in the notes menu.
const MAX_NOTE_CHARS: usize = 500;

/// What the stage is, as the frame draws it (an owned copy, so that drawing can change the tab).
enum Draw {
    Opening,
    Open,
    Error(String),
    Unavailable(Unavailable),
    NoAddon,
}

fn short(text: &str) -> String {
    text.chars().take(MAX_NAME_CHARS).collect()
}

/// A button of the toolbar: its name for a screen reader and its tooltip are the same words.
fn tool(ui: &mut Ui, text: impl Into<String>, tip: &str) -> Response {
    let button = ui.button(text.into());
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    button.on_hover_text(tip)
}

/// how far one Shift+arrow moves the view, in screen points
const PAN_STEP: f32 = 40.0;

impl DiagramTab {
    /// One frame of the tab: what it asks the window to do comes back.
    pub(super) fn ui(&mut self, ui: &mut Ui, env: &Env, keys_ok: bool) -> Vec<Out> {
        let mut out = Vec::new();
        let draw = match &self.stage {
            Stage::Stamping(_) | Stage::Opening(_) | Stage::Reading(_) => Draw::Opening,
            Stage::Open => Draw::Open,
            Stage::Error(why) => Draw::Error(why.clone()),
            Stage::Unavailable(why) => Draw::Unavailable(why.clone()),
            Stage::NoAddon => Draw::NoAddon,
        };
        match draw {
            Draw::Opening => self.ui_opening(ui),
            Draw::Open => {
                self.toolbar(ui, env, &mut out);
                self.canvas(ui, keys_ok, &mut out);
            }
            Draw::Error(why) => {
                self.note_block(ui, |ui, tab| {
                    theme::problem(ui, why);
                    if ui.button(tr("diagram-retry")).clicked() {
                        tab.retry(env);
                    }
                });
            }
            Draw::Unavailable(why) => ui_unavailable(ui, &why, &mut out),
            Draw::NoAddon => {
                theme::problem(ui, tr("diagram-no-addon"));
                program_button(ui, &mut out);
            }
        }
        out
    }

    /// A centred block of the tab with the frame of a note.
    fn note_block(&mut self, ui: &mut Ui, add: impl FnOnce(&mut Ui, &mut DiagramTab)) {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| add(ui, self));
    }

    /// The spinner with the name of the file and Cancel (the opening may take seconds: the helper starts, the file is read, the page is made).
    fn ui_opening(&mut self, ui: &mut Ui) {
        let name = self.rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut cancel = false;
        self.note_block(ui, |ui, _| {
            ui.add(crate::spinner::Spinner::new());
            ui.label(tr_args("diagram-opening", &[("name", name.as_str())]));
            cancel = tool(ui, tr("diagram-cancel"), &tr("diagram-cancel-tip")).clicked();
        });
        if cancel {
            self.cancel_opening();
        }
    }

    /// The person's Cancel: the call stops at its next step, and the tab says so with "Try again".
    pub(super) fn cancel_opening(&mut self) {
        match &self.stage {
            Stage::Opening(reply) => reply.cancel(),
            Stage::Stamping(_) | Stage::Reading(_) => self.stage = Stage::Error(tr("diagram-cancelled")),
            _ => {}
        }
    }

    /// Edits that are in the recovery folder and can be applied again (EXT-367).
    fn offer_bar(&mut self, ui: &mut Ui) {
        let Some(offer) = self.offer.as_ref().filter(|_| !self.dirty()) else { return };
        let said = offer.was.as_ref().map_or_else(
            || tr("diagram-recovered"),
            |was| {
                let was = was.display().to_string();
                let file = [("file", was.as_str())];
                if offer.away {
                    tr_args("diagram-recovered-away", &file)
                } else {
                    tr_args("diagram-recovered-renamed", &file)
                }
            },
        );
        ui.label(RichText::new(said).color(theme::palette().accent));
        if tool(ui, tr("diagram-recovered-apply"), &tr("diagram-recovered-apply-tip")).clicked() && self.takes_edits() {
            if let (Some(offer), Some(doc)) = (self.offer.take(), self.doc.as_mut()) {
                doc.restore(offer);
            }
        }
        if tool(ui, tr("diagram-recovered-later"), &tr("diagram-recovered-later-tip")).clicked() {
            self.offer = None;
        }
    }

    /// The row over the canvas.
    fn toolbar(&mut self, ui: &mut Ui, env: &Env, out: &mut Vec<Out>) {
        ui.horizontal_wrapped(|ui| {
            self.pages_bar(ui);
            self.zoom_bar(ui);
            self.layers_menu(ui);
            self.notes_menu(ui);
            let size = self.opened.as_ref().map_or(0, |o| o.file_bytes).to_string();
            if self.doc.is_some() {
                self.edit_bar(ui, out);
            } else {
                ui.label(RichText::new(tr("diagram-view-only")).color(theme::palette().muted)).on_hover_text(tr_args("diagram-file-size", &[("bytes", size.as_str())]));
            }
            if let Some(why) = self.read_only() {
                ui.label(RichText::new(tr_args("diagram-read-only-why", &[("why", why)])).color(theme::palette().muted));
            }
            let external = self.meta.as_ref().and_then(|m| m.format.decl.external_name.clone());
            if let Some(name) = external {
                if tool(ui, tr_args("diagram-open-external", &[("name", name.as_str())]), &tr("diagram-open-external-tip")).clicked() {
                    out.push(Out::OpenInProgram);
                }
            }
            if tool(ui, tr("diagram-reload"), &tr("diagram-reload-tip")).clicked() {
                self.reload_now(env);
            }
            self.status_notes(ui);
            self.offer_bar(ui);
        });
    }

    /// What went wrong besides the diagram itself, each in words.
    fn status_notes(&self, ui: &mut Ui) {
        let n = &self.notes;
        let problems = [
            n.reload_error.as_ref().map(|why| tr_args("diagram-reload-failed", &[("why", why.as_str())])),
            n.page_error.as_ref().map(|why| tr_args("diagram-page-failed", &[("why", why.as_str())])),
            n.file_gone.then(|| tr("diagram-file-gone")),
            n.picture_gone.then(|| tr("diagram-picture-gone")),
        ];
        for text in problems.into_iter().flatten() {
            ui.label(RichText::new(text).color(theme::palette().link_missing));
        }
    }

    /// The pages: tabs when there are a few, a menu when there are many; nothing for a diagram of one page.
    fn pages_bar(&mut self, ui: &mut Ui) {
        let Some(opened) = &self.opened else { return };
        if opened.pages.len() < 2 {
            return;
        }
        let active = self.target.as_ref().or(self.current.as_ref());
        let mut pick: Option<String> = None;
        if opened.pages.len() <= MAX_PAGE_TABS {
            for p in &opened.pages {
                if ui.selectable_label(active == Some(&p.id), short(&p.name)).clicked() {
                    pick = Some(p.id.clone());
                }
            }
        } else {
            let shown = opened.pages.iter().find(|p| Some(&p.id) == active).map_or_else(|| tr("diagram-page"), |p| short(&p.name));
            ui.menu_button(shown, |ui| {
                egui::ScrollArea::vertical().max_height(MENU_HEIGHT).show(ui, |ui| {
                    for p in &opened.pages {
                        if ui.selectable_label(active == Some(&p.id), short(&p.name)).clicked() {
                            pick = Some(p.id.clone());
                            ui.close();
                        }
                    }
                });
            });
        }
        if let Some(id) = pick {
            self.goto(&id);
        }
    }

    /// Zoom out, the zoom, zoom in and fit (the buttons of the Excalidraw view, with the same camera).
    fn zoom_bar(&mut self, ui: &mut Ui) {
        let canvas = self.canvas;
        let usable = canvas.width() > 1.0 && canvas.height() > 1.0;
        if tool(ui, "−", &tr("diagram-zoom-out")).clicked() && usable {
            self.camera.zoom_about(canvas, 1.0 / 1.2);
        }
        if tool(ui, format!("{:.0}%", self.camera.zoom * 100.0), &tr("diagram-zoom-reset")).clicked() && usable {
            self.camera.zoom_about(canvas, 1.0 / self.camera.zoom);
        }
        if tool(ui, "+", &tr("diagram-zoom-in")).clicked() && usable {
            self.camera.zoom_about(canvas, 1.2);
        }
        if tool(ui, tr("diagram-fit"), &tr("diagram-fit-tip")).clicked() {
            self.fit_now();
        }
    }

    /// The layers of the page shown with a check each: the person's choice for this tab, starting from what the layers say (EXT-381).
    fn layers_menu(&mut self, ui: &mut Ui) {
        let layers: Vec<(String, String, bool)> = self.shown().map(|s| s.page.layers.iter().map(|l| (l.id.clone(), l.name.clone(), l.visible)).collect()).unwrap_or_default();
        if layers.is_empty() {
            return;
        }
        let mut set: Option<(String, bool)> = None;
        ui.menu_button(tr("diagram-layers"), |ui| {
            egui::ScrollArea::vertical().max_height(MENU_HEIGHT).show(ui, |ui| {
                for (id, name, visible) in &layers {
                    let mut on = *visible;
                    if ui.checkbox(&mut on, short(name)).changed() {
                        set = Some((id.clone(), on));
                    }
                }
            });
        })
        .response
        .on_hover_text(tr("diagram-layers-tip"));
        if let Some((id, on)) = set {
            self.set_layer(&id, on);
        }
    }

    /// The add-on's notes about the file (what it could not show), each bounded, and the notes about the page shown, apart from them: they change with the page.
    fn notes_menu(&self, ui: &mut Ui) {
        let file = self.opened.as_ref().map_or(&[][..], |o| o.notes.as_slice());
        let page = self.shown().map_or(&[][..], |s| s.notes.as_slice());
        if file.is_empty() && page.is_empty() {
            return;
        }
        let count = (file.len() + page.len()).to_string();
        ui.menu_button(tr_args("diagram-notes", &[("count", count.as_str())]), |ui| {
            ui.set_max_width(360.0);
            egui::ScrollArea::vertical().max_height(MENU_HEIGHT).show(ui, |ui| {
                for (heading, notes) in [(tr("diagram-notes-file"), file), (tr("diagram-notes-page"), page)] {
                    if notes.is_empty() {
                        continue;
                    }
                    // (a heading only when there are two kinds of notes to tell apart)
                    if !file.is_empty() && !page.is_empty() {
                        ui.label(egui::RichText::new(heading.clone()).strong());
                    }
                    for note in notes {
                        ui.label(note.chars().take(MAX_NOTE_CHARS).collect::<String>());
                    }
                }
            });
        });
    }

    /// The canvas: fit on the first frame of a page, pan, zoom, keys, the page, the tooltip and the link under the pointer.
    fn canvas(&mut self, ui: &mut Ui, keys_ok: bool, out: &mut Vec<Out>) {
        let pal = theme::palette();
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        self.canvas = rect;
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::ZERO, canvas_background(pal.dark));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, self.describe()));
        if self.fit_due && self.shown().is_some() {
            self.fit_now();
        }
        self.camera.wheel(ui, rect, &resp);
        if !self.drag_item(ui, &resp, rect) && resp.dragged() {
            self.camera.pan(resp.drag_delta());
        }
        if keys_ok {
            self.keys(ui);
            self.edit_keys(ui);
        }
        let view = self.camera.view(rect);
        let none = HashSet::new();
        let Some(shown) = self.shown() else {
            ui.put(egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(28.0)), crate::spinner::Spinner::new());
            return;
        };
        let state = |p: &Picture| shown.pictures.state(p);
        paint_page(&painter, &PageView { page: &shown.page, index: &shown.index, view, look: &Look::from_palette(&pal), hidden_layers: &none, pictures: &state });
        self.paint_selection(ui, &painter, view);
        let hit = resp.hover_pos().and_then(|pos| hit_test(&shown.page, &shown.index, view.to_world(pos), view.zoom, &none));
        let (link, tip) = hit.map_or((None, None), |h| (h.link().map(str::to_owned), h.tooltip().map(str::to_owned)));
        // (only over the canvas: the cursor of the rest of the window is not ours)
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(if resp.dragged() {
                egui::CursorIcon::Grabbing
            } else if link.is_some() {
                egui::CursorIcon::PointingHand
            } else {
                egui::CursorIcon::Grab
            });
        }
        if link.is_some() || tip.is_some() {
            resp.clone().on_hover_ui_at_pointer(|ui| {
                if let Some(tip) = &tip {
                    ui.label(tip.chars().take(MAX_HOVER_CHARS).collect::<String>());
                }
                if let Some(link) = &link {
                    ui.label(RichText::new(link.chars().take(MAX_HOVER_CHARS).collect::<String>()).color(pal.link));
                }
            });
        }
        if let (true, Some(link)) = (resp.clicked(), link) {
            out.extend(self.follow(&link));
        }
    }

    /// Plus, minus, 0 (100 %), Page up and Page down (the page before and after), Shift+arrows (pan).
    fn keys(&mut self, ui: &Ui) {
        let by = ui.input_mut(|i| {
            [(Key::ArrowLeft, Vec2::new(1.0, 0.0)), (Key::ArrowRight, Vec2::new(-1.0, 0.0)), (Key::ArrowUp, Vec2::new(0.0, 1.0)), (Key::ArrowDown, Vec2::new(0.0, -1.0))]
                .into_iter()
                .filter(|(key, _)| i.consume_key(Modifiers::SHIFT, *key))
                .fold(Vec2::ZERO, |sum, (_, d)| sum + d * PAN_STEP)
        });
        if by != Vec2::ZERO {
            self.camera.pan(by);
        }
        let (plus, minus, zero, up, down) = ui.input(|i| {
            if i.modifiers.command || i.modifiers.alt {
                return (false, false, false, false, false);
            }
            (i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals), i.key_pressed(Key::Minus), i.key_pressed(Key::Num0), i.key_pressed(Key::PageUp), i.key_pressed(Key::PageDown))
        });
        let canvas = self.canvas;
        if plus {
            self.camera.zoom_about(canvas, 1.2);
        }
        if minus {
            self.camera.zoom_about(canvas, 1.0 / 1.2);
        }
        if zero {
            self.camera.zoom_about(canvas, 1.0 / self.camera.zoom);
        }
        if up {
            self.step_page(-1);
        }
        if down {
            self.step_page(1);
        }
    }
}

/// "Open with the system's program" for a file no add-on opens (the existing opener with its checks).
fn program_button(ui: &mut Ui, out: &mut Vec<Out>) {
    if tool(ui, tr("diagram-open-program"), &tr("diagram-open-program-tip")).clicked() {
        out.push(Out::OpenInProgram);
    }
}

/// The note of EXT-365: which add-on opens the file and why it does not now, with the button that fits.
fn ui_unavailable(ui: &mut Ui, why: &Unavailable, out: &mut Vec<Out>) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        match why {
            Unavailable::Off { addon, addon_name } => {
                theme::problem(ui, tr_args("diagram-note-off", &[("name", addon_name.as_str())]));
                if tool(ui, tr_args("diagram-enable", &[("name", addon_name.as_str())]), &tr("diagram-enable-tip")).clicked() {
                    out.push(Out::Enable(addon.clone()));
                }
            }
            Unavailable::Disabled { addon, addon_name, why } => {
                theme::problem(ui, tr_args("diagram-note-disabled", &[("name", addon_name.as_str()), ("why", why.as_str())]));
                if tool(ui, tr("diagram-addon-settings"), &tr("diagram-addon-settings-tip")).clicked() {
                    out.push(Out::AddonPage(addon.clone()));
                }
            }
        }
        program_button(ui, out);
    });
}
