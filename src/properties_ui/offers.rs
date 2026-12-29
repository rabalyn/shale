//! What the properties card offers while a name or a value is typed (EDIT-491). The card knows the shape of a list only: who
//! fills it is set by the window ([`install`]), the same source as the lists of the editor.

use crate::theme;
use eframe::egui::{self, Id, RichText, Ui};
use std::path::Path;
use std::sync::Arc;

/// How many entries are shown at once.
const SHOWN: usize = 5;

/// One entry: what is shown, what is written, the grey text beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub label: String,
    pub value: String,
    pub detail: String,
}

/// The source of the entries. `head` is the front matter of the note `rel`.
pub(crate) trait Offers: Send + Sync {
    /// the names of properties the note can get
    fn names(&self, rel: &Path, head: &str) -> Arc<Vec<Entry>>;
    /// is `key` a list, even while the note holds none or one?
    fn many(&self, key: &str) -> bool;
    /// the values of the property `key`
    fn values(&self, rel: &Path, head: &str, key: &str) -> Arc<Vec<Entry>>;
}

#[derive(Clone)]
struct Installed(Arc<dyn Offers>);

#[derive(Clone)]
struct Head(Arc<str>);

fn source_id() -> Id {
    Id::unique("shale-property-offers")
}

/// The window says who fills the lists.
pub(crate) fn install(ctx: &egui::Context, offers: Arc<dyn Offers>) {
    ctx.data_mut(|d| d.insert_temp(source_id(), Installed(offers)));
}

fn head_id(rel: &Path) -> Id {
    Id::unique(("shale-property-head", rel))
}

/// The card of the note `rel` with the text `text` is being drawn.
pub(super) fn open(ui: &Ui, rel: &Path, text: &str) {
    let head = Head(Arc::from(crate::markdown::front_matter_head(text)));
    ui.ctx().data_mut(|d| d.insert_temp(head_id(rel), head));
}

fn context(ui: &Ui, rel: &Path) -> Option<(Arc<dyn Offers>, Arc<str>)> {
    ui.ctx().data(|d| Some((d.get_temp::<Installed>(source_id())?.0, d.get_temp::<Head>(head_id(rel))?.0)))
}

/// Is a button of the pointer pressed or let go on the list drawn below the field `field` at the last frame? A field that is left
/// by a click there is not done yet: what was typed in it was a filter, not the value.
pub(super) fn held(ui: &Ui, field: Id) -> bool {
    let area: Option<egui::Rect> = ui.ctx().data(|d| d.get_temp(field.with("offers")));
    ui.input(|i| i.pointer.interact_pos().filter(|_| i.pointer.any_down() || i.pointer.any_released())).zip(area).is_some_and(|(p, r)| r.contains(p))
}

/// Draw the entries that match `typed` below the field `field`; the one clicked. `open`: the field is in use.
fn show(ui: &mut Ui, field: Id, open: bool, entries: &[Entry], typed: &str) -> Option<Entry> {
    let area = field.with("offers");
    let typed = typed.trim().to_lowercase();
    let hits: Vec<&Entry> = entries.iter().filter(|e| e.label.to_lowercase().contains(&typed) && e.label.to_lowercase() != typed).take(SHOWN).collect();
    if !open || hits.is_empty() {
        ui.ctx().data_mut(|d| d.remove::<egui::Rect>(area));
        return None;
    }
    let mut picked = None;
    let drawn = ui.vertical(|ui| {
        for e in hits {
            ui.horizontal(|ui| {
                let name = crate::clickable::clickable(ui, egui::Label::new(RichText::new(&e.label).small().color(theme::palette().tag)));
                if name.clicked() {
                    picked = Some(e.clone());
                }
                if !e.detail.is_empty() {
                    ui.label(RichText::new(&e.detail).small().color(theme::palette().muted));
                }
            });
        }
    });
    ui.ctx().data_mut(|d| d.insert_temp(area, drawn.response.rect));
    picked
}

/// The names below the field of a new property; the one clicked.
pub(super) fn names(ui: &mut Ui, field: Id, open: bool, rel: &Path, typed: &str) -> Option<String> {
    let (offers, head) = context(ui, rel).filter(|_| open)?;
    show(ui, field, open, &offers.names(rel, &head), typed).map(|e| e.value)
}

/// The values of `key` below its field; the one clicked.
pub(super) fn values(ui: &mut Ui, field: Id, open: bool, rel: &Path, key: &str, typed: &str) -> Option<String> {
    let (offers, head) = context(ui, rel).filter(|_| open)?;
    show(ui, field, open, &offers.values(rel, &head, key), typed).map(|e| e.value)
}

/// Is `key` a list, even while the note `rel` holds none or one of it? A pick then adds to what is there and replaces nothing.
pub(super) fn many(ui: &Ui, rel: &Path, key: &str) -> bool {
    context(ui, rel).is_some_and(|(offers, _)| offers.many(key))
}
