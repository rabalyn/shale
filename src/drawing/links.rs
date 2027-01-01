//! Links in drawings and the read-only view (a child module of `drawing`):
//! - an element whose text holds a `[[link]]` (or whose Excalidraw `link` field is set) gets a
//!   link mark at its top-right corner; clicking the mark, or "Open link" of the right-click menu, follows it,
//! - Obsidian canvases are shown read-only: pan, zoom and follow links, nothing else.

use super::*;
use crate::editor::EditorAction;
use crate::vault::Vault;
use eframe::egui::{Sense, UiBuilder};

/// What the drawing view asks the app to do.
pub enum DrawingAction {
    /// the same things a note's text box asks for (follow a link, files added, new contact)
    Editor(EditorAction),
    /// make an editable drawing from this canvas
    ConvertCanvas,
}

/// Where an element links to.
#[derive(Clone, Debug, PartialEq)]
pub enum ElementLink {
    Note { target: String, heading: Option<String> },
    Url(String),
}

impl ElementLink {
    fn action(&self, new_tab: bool) -> DrawingAction {
        DrawingAction::Editor(match self {
            ElementLink::Note { target, heading } => EditorAction::OpenLink { target: target.clone(), heading: heading.clone(), new_tab, at: None },
            ElementLink::Url(url) => EditorAction::OpenUrl(url.clone()),
        })
    }
}

/// The first `[[link]]` (or markdown link) in a text, else the first web address.
fn link_in_text(text: &str) -> Option<ElementLink> {
    if let Some(l) = crate::markdown::find_links(text).into_iter().find(|l| !l.target.is_empty()) {
        return Some(ElementLink::Note { target: l.target, heading: l.heading });
    }
    crate::lists::find_web_links(text).into_iter().next().map(|w| ElementLink::Url(w.url))
}

/// Where `e` links to: its Excalidraw `link` field, else a link in its text (a shape, line or arrow: its label).
/// Labels themselves have no link of their own; their shape carries it.
pub fn element_link(scene: &Scene, e: &Element) -> Option<ElementLink> {
    if let Some(l) = e.extra.get("link").and_then(Value::as_str).map(str::trim).filter(|l| !l.is_empty()) {
        return link_in_text(l).or_else(|| Some(if l.contains("://") { ElementLink::Url(l.to_string()) } else { ElementLink::Note { target: l.to_string(), heading: None } }));
    }
    if e.kind == "text" {
        return if container_of(e).is_none() { link_in_text(e.text.as_deref()?) } else { None };
    }
    if is_labelable(e) {
        let label = scene.live().find(|t| t.kind == "text" && container_of(t).as_deref() == Some(e.id.as_str()))?;
        return link_in_text(label.text.as_deref()?);
    }
    None
}

/// The texts of an element that may hold links, as stored: the plugin's raw text (with link
/// markup) wins over the original text, which wins over the shown text; then the `link` field.
fn link_texts(e: &Element) -> impl Iterator<Item = &str> {
    let field = |k: &str| e.extra.get(k).and_then(Value::as_str);
    let text = field("rawText").or_else(|| field("originalText")).or(e.text.as_deref());
    text.into_iter().chain(field("link"))
}

/// The links of a drawing for the vault's link index: one line per element text or `link` field
/// that holds a link. A bare note name in a `link` field becomes `[[name]]`; web addresses are left
/// out (they are not vault links). A plugin drawing (`rel`, with the text `file_text`) has one line more per picture of the vault that its
/// `## Embedded Files` names (DRAW-016); a canvas counts its file cards already.
pub fn link_lines(scene: &Scene, rel: &std::path::Path, file_text: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for e in scene.live() {
        for t in link_texts(e) {
            let t = t.trim().replace('\n', " ");
            let line = if crate::markdown::find_links(&t).iter().any(|l| !l.target.is_empty()) {
                t
            } else if !t.is_empty() && !t.contains("://") && e.extra.get("link").and_then(Value::as_str).map(str::trim) == Some(t.as_str()) {
                format!("[[{t}]]")
            } else {
                continue;
            };
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
    }
    // (without a picture the file is not looked through again)
    if crate::drawing::excalidraw_md::is_plugin_file(rel) && !scene.embedded.is_empty() {
        for target in crate::drawing::pictures::entry_targets(file_text) {
            let line = format!("[[{target}]]");
            if crate::media::outside::spot(&target).is_none() && !lines.contains(&line) {
                lines.push(line);
            }
        }
    }
    lines.join("\n")
}

/// Apply `edit` to every text of a drawing file that can hold a link (shown, original and raw
/// text, `link` field) and, in a plugin drawing, to the entries of `## Embedded Files`. Returns the new file text in the file's own
/// format, or None if nothing changed; when only entries change, every other byte stays. Canvases are not rewritten here (an error); they go through `canvas_rewrite` (EDIT-190).
pub fn rewrite_link_texts(rel: &std::path::Path, file_text: &str, edit: &dyn Fn(&str) -> String) -> Result<Option<String>, String> {
    if crate::drawing::canvas::is_canvas_path(rel) {
        return Err("a canvas is rewritten by canvas_rewrite, not here".into());
    }
    let mut scene = Scene::from_file_text(rel, file_text)?;
    let mut any = false;
    for e in scene.elements.iter_mut() {
        if let Some(t) = &e.text {
            let new = edit(t);
            if new != *t {
                e.text = Some(new);
                any = true;
            }
        }
        for key in ["originalText", "rawText", "link"] {
            if let Some(t) = e.extra.get(key).and_then(Value::as_str) {
                let new = edit(t);
                if new != t {
                    e.extra.insert(key.into(), json!(new));
                    any = true;
                }
            }
        }
    }
    if !crate::drawing::excalidraw_md::is_plugin_file(rel) {
        return Ok(any.then(|| scene.to_json()));
    }
    let entries = |text: &str| crate::drawing::pictures::rewrite_entries(text, edit);
    if !any {
        return Ok(entries(file_text));
    }
    let written = crate::drawing::excalidraw_md::write(file_text, &scene)?;
    Ok(Some(entries(&written).unwrap_or(written)))
}

/// What `relink_text` changes in one element: its shown text and the copies of it that the file keeps.
struct TextEdit {
    id: String,
    text: Option<String>,
    extra: Vec<(&'static str, String)>,
}

impl DrawingDoc {
    /// A red link to `target` made a note whose link name is `new_stem` (a date prefix, a portable
    /// name; EDIT-001, LINK-005): the links to `target` in the texts of the drawing are rewritten
    /// to reach it, in the text being edited too (its box is not committed yet). One undo step:
    /// the one an edit of a text already took, else a step of its own. False when no text links
    /// to `target`.
    pub fn relink_text(&mut self, target: &str, new_stem: &str) -> bool {
        let editing = self.ed.editing_text.clone();
        let new_buf = editing.as_ref().and_then(|_| crate::markdown::relink_to(&self.ed.text_buf, target, new_stem));
        let mut edits: Vec<TextEdit> = vec![];
        for e in self.scene.live().filter(|e| editing.as_deref() != Some(e.id.as_str())) {
            let text = e.text.as_deref().and_then(|t| crate::markdown::relink_to(t, target, new_stem));
            let extra: Vec<(&'static str, String)> = ["originalText", "rawText"].into_iter().filter_map(|k| Some((k, crate::markdown::relink_to(e.extra.get(k)?.as_str()?, target, new_stem)?))).collect();
            if text.is_some() || !extra.is_empty() {
                edits.push(TextEdit { id: e.id.clone(), text, extra });
            }
        }
        if new_buf.is_none() && edits.is_empty() {
            return false;
        }
        if editing.is_none() {
            self.snapshot();
        }
        if let Some(buf) = new_buf {
            self.ed.text_buf = buf;
        }
        let ids: Vec<String> = edits.iter().map(|e| e.id.clone()).collect();
        for TextEdit { id, text, extra } in edits {
            if let Some(e) = self.scene.elements.iter_mut().find(|e| e.id == id) {
                if text.is_some() {
                    e.text = text;
                }
                for (k, v) in extra {
                    e.extra.insert(k.into(), json!(v));
                }
            }
        }
        self.touch_ids(&ids);
        self.changed();
        true
    }

    /// Start editing the text `id` as a double click does (tests of what happens to a text while it is edited).
    #[cfg(test)]
    pub(crate) fn edit_text_for_test(&mut self, id: &str) {
        self.start_text(Pos2::ZERO, Some(id.to_string()));
    }

    /// The text being edited (its box), if a text is.
    pub fn edited_text(&self) -> Option<&str> {
        self.ed.editing_text.as_ref().map(|_| self.ed.text_buf.as_str())
    }

    /// Put the text cursor at char `at` of the text being edited, at the next frame.
    pub fn set_text_cursor(&mut self, at: usize) {
        self.ed.text_cursor = Some(at);
    }

    /// Every element with a link: (id, link, mark rect on screen), topmost last.
    pub(super) fn links_on_screen(&self, view: &View) -> Vec<(String, ElementLink, Rect)> {
        self.scene.shown().filter(|e| self.ed.editing_text.as_deref() != Some(e.id.as_str())).filter_map(|e| element_link(&self.scene, e).map(|l| (e.id.clone(), l, link_mark_rect(view, e.bounds())))).collect()
    }

    /// The link whose mark is under `p` (screen), topmost first.
    pub(super) fn mark_at(&self, view: &View, p: Pos2) -> Option<ElementLink> {
        self.links_on_screen(view).into_iter().rev().find(|(_, _, r)| r.contains(p)).map(|x| x.1)
    }

    /// The link of the topmost element under `wp` (world). Read-only, a card counts anywhere
    /// inside its box (there is nothing to select, and canvas cards are often unfilled).
    pub(super) fn link_at(&self, wp: Pos2, tol: f32) -> Option<ElementLink> {
        let e = if self.read_only.is_some() {
            let live: Vec<&Element> = self.scene.shown().collect();
            live.into_iter().rev().filter(|e| container_of(e).is_none() && !e.is_linear()).find(|e| e.bounds().expand(tol).contains(wp))?
        } else {
            let id = self.topmost_hit(wp, tol)?;
            self.scene.live().find(|e| e.id == id)?
        };
        element_link(&self.scene, e)
    }

    /// Paint the link marks; hovering one shows where it goes. Returns true if the pointer is on one.
    pub(super) fn paint_links(&self, ui: &Ui, painter: &egui::Painter, view: &View, resp: &egui::Response, vault: &Vault) -> bool {
        let hover = ui.input(|i| i.pointer.hover_pos()).filter(|p| resp.rect.contains(*p));
        let mut on_mark = false;
        for (_, link, r) in self.links_on_screen(view) {
            let (colour, tip) = match &link {
                ElementLink::Note { target, .. } if vault.exists(target, Some(&self.rel)) => (crate::theme::palette().link, format!("Open “{target}”")),
                ElementLink::Note { target, .. } => (crate::theme::palette().link_missing, format!("Create note “{target}”")),
                ElementLink::Url(url) => (crate::theme::palette().link, url.clone()),
            };
            let hot = hover.is_some_and(|p| r.contains(p));
            paint_link_mark(painter, r, colour, hot);
            if hot {
                on_mark = true;
                // a note that is there: the pointer's stay on the mark opens the preview below it (EDIT-168)
                if let ElementLink::Note { target, heading } = &link {
                    if vault.exists(target, Some(&self.rel)) {
                        let target = crate::link_preview::Target::Link { target: target.clone(), heading: heading.clone(), from: self.rel.clone() };
                        crate::link_preview::report_hover(ui.ctx(), crate::link_preview::Hover { target, anchor: r });
                    }
                }
                if crate::link_preview::is_open(ui.ctx()) {
                    continue;
                }
                resp.clone().on_hover_ui_at_pointer(|ui| {
                    ui.label(egui::RichText::new(&tip).color(colour));
                    ui.label(egui::RichText::new("Click to follow · Shift opens a new tab").small().color(crate::theme::palette().muted));
                });
            }
        }
        on_mark
    }

    /// A click at `sp` (screen) that follows a link: on a mark, or, when read-only, anywhere on an
    /// element with a link.
    pub(super) fn follow_click(&self, ui: &Ui, view: &View, sp: Pos2, tol: f32) -> Option<DrawingAction> {
        let m = ui.input(|i| i.modifiers);
        let link = self.mark_at(view, sp).or_else(|| self.read_only.is_some().then(|| self.link_at(view.to_world(sp), tol)).flatten())?;
        Some(link.action(m.shift))
    }

    /// What following the link of the element at `at` (world) asks of the app; with no point, of the one selected element.
    pub(super) fn link_of(&self, at: Option<Pos2>) -> Option<DrawingAction> {
        let link = match at {
            Some(p) => self.link_at(p, 6.0 / self.ed.camera.zoom),
            None => {
                let [id] = self.ed.selection.as_slice() else { return None };
                self.scene.live().find(|e| e.id == *id).and_then(|e| element_link(&self.scene, e))
            }
        }?;
        Some(link.action(false))
    }

    /// The view of a drawing that can't be edited (an Obsidian canvas): pan, zoom, follow links.
    pub(super) fn ui_read_only(&mut self, ui: &mut Ui, dark: bool, vault: &Vault) -> Option<DrawingAction> {
        let mut action = None;
        if !self.decorated {
            self.decorated = true;
            crate::drawing::canvas::decorate(&mut self.scene, vault, &self.rel);
            self.scene_written();
        }
        self.ed.ui_rects.clear();
        let url = |url: String| Some(DrawingAction::Editor(EditorAction::OpenUrl(url)));
        if let Some(open) = crate::draw_editor::credits::strip(self, ui) {
            action = url(open);
        }
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        self.ed.ui_rects.push("canvas", rect);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::ZERO, canvas_background(dark));
        self.ed.camera.fit_once(rect, || self.scene.bounds());
        self.ed.camera.wheel(ui, rect, &resp);
        if resp.dragged() {
            self.ed.camera.pan(resp.drag_delta());
        }
        let view = self.ed.camera.view(rect);
        paint_grid(&painter, rect, &view, dark);
        // tidy labels and connections in memory only: the file is never written
        if self.sync_labels(ui.ctx()) {
            self.scene_written();
        }
        self.update_bindings();
        self.refresh_cable_colours();
        let pics = crate::drawing::pictures::textures(ui.ctx(), &self.scene, vault, &self.rel);
        self.refresh_far(ui.ctx(), &view, painter.clip_rect());
        paint_seen(&painter, &self.scene, &view, dark, None, &pics, self.far.seen());
        let on_mark = self.paint_links(ui, &painter, &view, &resp, vault);
        let tol = 6.0 / self.ed.camera.zoom;
        if resp.clicked() {
            if let Some(sp) = resp.interact_pointer_pos() {
                action = self.follow_click(ui, &view, sp, tol);
            }
        }
        if resp.hovered() {
            let over_link = on_mark || ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| self.link_at(view.to_world(p), tol).is_some());
            ui.ctx().set_cursor_icon(if resp.dragged() {
                egui::CursorIcon::Grabbing
            } else if over_link {
                egui::CursorIcon::PointingHand
            } else {
                egui::CursorIcon::Grab
            });
        }

        // what this is, and the way to an editable copy
        let w = 520.0_f32.min(rect.width() - 20.0);
        let r = Rect::from_min_size(Pos2::new(rect.center().x - w / 2.0, rect.min.y + 10.0), Vec2::new(w, 44.0));
        blocker(ui, r, "read-only-block");
        let mut child = ui.new_child(UiBuilder::new().max_rect(r).layout(egui::Layout::top_down(egui::Align::Center)));
        panel_frame(child.visuals()).show(&mut child, |ui| {
            ui.horizontal(|ui| {
                let why = self.read_only.clone().unwrap_or_default();
                ui.label(why);
                let b = ui.button("Convert to drawing…");
                self.ed.ui_rects.push("convert", b.rect);
                if b.on_hover_text("Make an editable Excalidraw drawing next to it (the canvas file is not changed)").clicked() {
                    action = Some(DrawingAction::ConvertCanvas);
                }
            });
        });
        crate::clickable::focus_ring(ui, &resp);
        crate::draw_editor::zoom_bar(self, ui, rect);
        crate::draw_editor::legend(self, ui, rect, dark);
        if let Some(open) = crate::draw_editor::credits::notices(self, ui) {
            action = url(open);
        }
        if let Some(why) = crate::draw_editor::shown_only(self, ui, rect, &resp) {
            action = Some(DrawingAction::Editor(EditorAction::Say(why)));
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene_with(elements: &str) -> Scene {
        Scene::parse(&format!(r#"{{"type":"excalidraw","version":2,"elements":[{elements}]}}"#)).unwrap()
    }

    // spec: DRAW-015
    #[test]
    fn links_of_elements() {
        let s = scene_with(
            r#"{"id":"r","type":"rectangle","x":0,"y":0,"width":100,"height":50},
               {"id":"l","type":"text","x":10,"y":10,"text":"see [[Plan#Goals]] now","containerId":"r"},
               {"id":"t","type":"text","x":200,"y":0,"text":"docs at https://example.org/x"},
               {"id":"f","type":"ellipse","x":0,"y":100,"width":10,"height":10,"link":"[[Other]]"},
               {"id":"u","type":"diamond","x":0,"y":200,"width":10,"height":10,"link":"https://example.com"},
               {"id":"n","type":"rectangle","x":0,"y":300,"width":10,"height":10,"link":"Bare name"},
               {"id":"p","type":"text","x":0,"y":400,"text":"plain"}"#,
        );
        let link = |id: &str| element_link(&s, s.elements.iter().find(|e| e.id == id).unwrap());
        assert_eq!(link("r"), Some(ElementLink::Note { target: "Plan".into(), heading: Some("Goals".into()) }), "a shape links through its label");
        assert_eq!(link("l"), None, "the label itself carries no mark");
        assert_eq!(link("t"), Some(ElementLink::Url("https://example.org/x".into())));
        assert_eq!(link("f"), Some(ElementLink::Note { target: "Other".into(), heading: None }));
        assert_eq!(link("u"), Some(ElementLink::Url("https://example.com".into())));
        assert_eq!(link("n"), Some(ElementLink::Note { target: "Bare name".into(), heading: None }));
        assert_eq!(link("p"), None);
    }

    // spec: DRAW-021
    #[test]
    fn lines_and_arrows_link_through_their_labels() {
        let s = scene_with(
            r#"{"id":"a","type":"arrow","x":0,"y":0,"width":100,"height":0,"points":[[0,0],[100,0]],"boundElements":[{"id":"al","type":"text"}]},
               {"id":"al","type":"text","x":10,"y":-10,"text":"see [[Plan]]","containerId":"a"},
               {"id":"b","type":"line","x":0,"y":50,"width":100,"height":0,"points":[[0,0],[100,0]],"boundElements":[{"id":"bl","type":"text"}]},
               {"id":"bl","type":"text","x":10,"y":40,"text":"see [[Other]]","containerId":"b"},
               {"id":"c","type":"line","x":0,"y":90,"width":100,"height":0,"points":[[0,0],[100,0]]}"#,
        );
        let link = |id: &str| element_link(&s, s.elements.iter().find(|e| e.id == id).unwrap());
        assert_eq!(link("a"), Some(ElementLink::Note { target: "Plan".into(), heading: None }));
        assert_eq!(link("al"), None);
        assert_eq!(link("b"), Some(ElementLink::Note { target: "Other".into(), heading: None }));
        assert_eq!(link("bl"), None);
        assert_eq!(link("c"), None);
    }
}
