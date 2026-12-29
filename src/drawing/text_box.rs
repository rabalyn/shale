//! The text box of a drawing while it is open (a child module of `drawing`, DATA-031, #1468): what is typed is an unsaved edit from the
//! first key on, and what is written (the file, a conflict copy, the recovery folder, an export) has the typed text in its element,
//! made by the one function [`close_box`] that closing the box uses too. The box itself, its cursor, the selection and the undo step stay as
//! they are.

use super::*;
use std::borrow::Cow;

/// What the open text box started with, and what the last frame saw of it.
#[derive(Default)]
pub(super) struct BoxEdit {
    /// the text when the box was opened (empty for a new element)
    pub(super) base: String,
    /// the text the last frame saw: when `text_buf` differs from it, the drawing has an unsaved edit
    pub(super) seen: String,
    /// the size that the text `seen` makes (as closing the box measures it), `None` before the first key
    pub(super) size: Option<(f64, f64)>,
}

/// The size the text `text` makes in the element `id`, measured as closing the box does; `None` when the element is not there. The label of a
/// shape wraps at the width of the shape, as the labels are laid out every frame (`sync_labels`), so what is written is what the closed box shows.
pub(super) fn measure_box(ctx: &egui::Context, elements: &[Element], id: &str, text: &str) -> Option<(f64, f64)> {
    let mut e = elements.iter().find(|e| e.id == id)?.clone();
    e.text = Some(text.to_string());
    let shape = container_of(&e).and_then(|c| elements.iter().find(|s| s.id == c && !s.is_deleted && is_labelable(s)));
    let wrap = shape.filter(|s| is_shape(s)).map(|s| (s.bounds().width() - 16.0).max(20.0));
    let size = ctx.fonts_mut(|f| f.layout_job(text_job(&e, 1.0, Color32::WHITE, wrap))).size();
    Some((size.x as f64, size.y as f64))
}

/// What closing the box of the element `id` with the text `text` (of the size `size`) makes of `elements`: an empty text deletes the element and
/// lets its container go, any other text goes into the element with its size. The one place that does it: closing the box and every writer use it.
pub(super) fn close_box(elements: &mut [Element], id: &str, text: &str, size: (f64, f64)) {
    let empty = text.trim().is_empty();
    if empty {
        let container = elements.iter().find(|e| e.id == id).and_then(container_of);
        if let Some(sh) = container.and_then(|c| elements.iter_mut().find(|e| e.id == c)) {
            let list: Vec<Value> = sh.extra.get("boundElements").and_then(|v| v.as_array()).cloned().unwrap_or_default().into_iter().filter(|b| b.get("id").and_then(|v| v.as_str()) != Some(id)).collect();
            sh.extra.insert("boundElements".into(), if list.is_empty() { Value::Null } else { Value::Array(list) });
        }
    }
    if let Some(e) = elements.iter_mut().find(|e| e.id == id) {
        if empty {
            e.is_deleted = true;
        } else {
            e.width = size.0;
            e.height = size.1;
            e.extra.insert("originalText".into(), json!(text));
            // the Obsidian plugin keeps the text with link markup here; keep it in step
            if e.extra.contains_key("rawText") {
                e.extra.insert("rawText".into(), json!(text));
            }
            e.text = Some(text.to_string());
        }
    }
}

impl DrawingDoc {
    /// Open the box of the element `id`; `text_buf` has its text.
    pub(super) fn open_box(&mut self, id: String) {
        self.box_edit = BoxEdit { base: self.text_buf.clone(), seen: self.text_buf.clone(), size: None };
        self.editing_text = Some(id);
    }

    /// End the box without changing the scene: the scene was replaced (an undo, or the element is gone), so the text of the box has no element.
    pub(super) fn drop_box(&mut self) {
        self.editing_text = None;
        self.text_buf.clear();
        self.box_edit = BoxEdit::default();
    }

    /// The element of the open box. When the scene was replaced and the element is gone, the box ends: no box points at an element that is gone or
    /// at another one (an undo, an outside change that is taken, a conflict).
    pub(super) fn box_of_a_live_element(&mut self) -> Option<String> {
        let id = self.editing_text.clone()?;
        if self.scene.elements.iter().any(|e| e.id == id) {
            return Some(id);
        }
        self.drop_box();
        None
    }

    /// After the editor of the frame: when the typed text is another than the last frame saw, the drawing is changed (dirty, `last_edit`) and the
    /// size of the text is measured, for the one element and not for the drawing. A box that was opened and not changed marks nothing.
    pub(super) fn sync_box(&mut self, ctx: &egui::Context) {
        if self.editing_text.is_none() || self.text_buf == self.box_edit.seen {
            return;
        }
        self.box_edit.seen.clone_from(&self.text_buf);
        self.box_edit.size = self.editing_text.as_deref().and_then(|id| measure_box(ctx, &self.scene.elements, id, &self.text_buf));
        self.changed();
    }

    /// The scene as it would be if the open text box were closed now: the one that is written, copied for a conflict, rescued and exported
    /// (DATA-031). Without an open box, or with one that was not changed, it is the scene itself. The box, its cursor, the selection and the undo
    /// step are not touched: the changes are made in a copy.
    pub(crate) fn scene_as_closed(&self) -> Cow<'_, Scene> {
        let (Some(id), text) = (self.editing_text.as_deref(), self.text_buf.as_str()) else { return Cow::Borrowed(&self.scene) };
        let Some(current) = self.scene.elements.iter().find(|e| e.id == id) else { return Cow::Borrowed(&self.scene) };
        if text == self.box_edit.base && !text.trim().is_empty() {
            return Cow::Borrowed(&self.scene);
        }
        let mut scene = self.scene.clone();
        close_box(&mut scene.elements, id, text, self.box_edit.size.unwrap_or((current.width, current.height)));
        let mut rng = self.rng.clone();
        scene.elements.iter_mut().filter(|e| e.id == id).for_each(|e| e.touch(&mut rng));
        Cow::Owned(scene)
    }

    /// Put what was typed into the open box into the scene, as closing the box does. An undo calls it first: the state it leaves behind for a
    /// redo then has the text.
    pub(super) fn put_typed_text_in_scene(&mut self) {
        let closed = match self.scene_as_closed() {
            Cow::Owned(scene) => scene,
            Cow::Borrowed(_) => return,
        };
        self.scene = closed;
    }

    /// A test types into the open box: the text is `text` and the frame has seen it.
    #[cfg(test)]
    pub(crate) fn type_in_box_for_test(&mut self, text: &str) {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
        self.text_buf = text.to_string();
        self.sync_box(&ctx);
    }

    /// Whether a text box is open (tests).
    #[cfg(test)]
    pub(crate) fn box_is_open(&self) -> bool {
        self.editing_text.is_some()
    }
}
